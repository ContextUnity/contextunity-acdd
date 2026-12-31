//! Scope-aware resolution of Rust type and macro names for member indexing.

use crate::languages::{dependency_registry::DependencyRegistry, types as languages};
use crate::models::interner::{LinkerInterner, SymbolId};
use crate::models::{Facts, Node};
use hashbrown::HashMap;

use super::super::forwarding::{
    is_crate_visible, is_module_scope, resolve_qualified_path, RustForwarding,
};

pub(super) struct RustMemberBuildTables<'a> {
    pub(super) by_qual: HashMap<&'a str, Vec<&'a Node>>,
    pub(super) by_id: HashMap<&'a str, &'a Node>,
    pub(super) modules_by_ns: HashMap<&'a str, Vec<&'a Node>>,
    pub(super) traits_by_parent_qual: HashMap<&'a str, Vec<&'a Node>>,
    pub(super) profile_paths: Vec<&'a str>,
}

pub(super) const RUST_ALIAS_DEPTH: usize = 64;

pub(super) struct RustMemberBuildEnv<'a, 'env> {
    pub(super) tables: &'env RustMemberBuildTables<'a>,
    pub(super) interner: &'env LinkerInterner<'a>,
    pub(super) flows:
        Option<&'env HashMap<SymbolId, &'env crate::semantic::typed_facts::FlowState>>,
    pub(super) forwarding: &'env RustForwarding<'a>,
    pub(super) dependencies: &'env DependencyRegistry,
}

pub(super) fn resolve_visible_macro<'a>(
    facts: &'a Facts,
    owner_mod: &'a Node,
    macro_raw: &str,
    tables: &RustMemberBuildTables<'a>,
    forwarding: &RustForwarding<'a>,
    crate_exported_macros: &HashMap<(&str, &str), Vec<&'a Node>>,
    dependencies: &DependencyRegistry,
) -> Option<&'a Node> {
    let normalized_macro = macro_raw
        .strip_prefix("$crate::")
        .map(|tail| format!("crate::{tail}"))
        .unwrap_or_else(|| macro_raw.to_owned());
    let mut candidates: Vec<&'a Node> = Vec::new();
    if normalized_macro.contains("::") {
        collect_macro_path_candidates(
            owner_mod,
            (&owner_mod.qualname, &normalized_macro),
            (tables, forwarding, crate_exported_macros, dependencies),
            &mut candidates,
        );
    } else {
        let mut scope = owner_mod.qualname.as_str();
        while !scope.is_empty() {
            let qual = format!("{scope}.{normalized_macro}");
            candidates.extend(
                tables
                    .by_qual
                    .get(qual.as_str())
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|n| {
                        n.kind == crate::models::tags::NodeKind::Macro && n.path == owner_mod.path
                    }),
            );
            scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
        }
        for import in facts.references.iter().filter(|reference| {
            reference.kind == "imports"
                && (reference.source == owner_mod.id
                    || owner_mod.qualname.starts_with(reference.source.as_str()))
        }) {
            let import_scope = facts
                .nodes
                .iter()
                .find(|n| n.id == import.source)
                .unwrap_or(owner_mod);
            if import.alias.as_deref() == Some(normalized_macro.as_str()) {
                let target_expr = import.module.as_deref().unwrap_or(&import.expression);
                collect_macro_path_candidates(
                    owner_mod,
                    (&import_scope.qualname, target_expr),
                    (tables, forwarding, crate_exported_macros, dependencies),
                    &mut candidates,
                );
            } else if import.alias.as_deref() == Some("*") {
                let target_expr = import.module.as_deref().unwrap_or(&import.expression);
                let target_ns = resolve_qualified_path(
                    &owner_mod.path,
                    &import_scope.qualname,
                    target_expr.strip_suffix('*').unwrap_or(target_expr),
                    dependencies,
                    &tables.profile_paths,
                );
                collect_forwarded_macros(
                    tables,
                    forwarding,
                    owner_mod,
                    target_ns.as_str(),
                    &normalized_macro,
                    &mut candidates,
                );
            }
        }
    }
    candidates.sort_by_key(|node| node.id.as_str());
    candidates.dedup_by_key(|node| node.id.as_str());
    (candidates.len() == 1).then(|| candidates[0])
}

fn collect_forwarded_macros<'a>(
    tables: &RustMemberBuildTables<'a>,
    forwarding: &RustForwarding<'a>,
    owner_mod: &Node,
    mod_qual: &str,
    mac_name: &str,
    out: &mut Vec<&'a Node>,
) {
    for provider in tables.modules_by_ns.get(mod_qual).into_iter().flatten() {
        for (name, targets) in forwarding.visible_bindings(provider, &owner_mod.qualname) {
            if name == mac_name {
                out.extend(
                    targets
                        .iter()
                        .filter(|n| n.kind == crate::models::tags::NodeKind::Macro),
                );
            }
        }
    }
}

type ExportedMacroMap<'a, 'k> = HashMap<(&'k str, &'k str), Vec<&'a Node>>;

fn collect_macro_path_candidates<'a>(
    owner_mod: &Node,
    (scope_qual, target_expr): (&str, &str),
    (tables, forwarding, crate_exported_macros, dependencies): (
        &RustMemberBuildTables<'a>,
        &RustForwarding<'a>,
        &ExportedMacroMap<'a, '_>,
        &DependencyRegistry,
    ),
    out: &mut Vec<&'a Node>,
) {
    let owner_crate_root = owner_mod
        .path
        .split_once("/src/")
        .map_or("", |(prefix, _)| prefix);
    let qual = resolve_qualified_path(
        &owner_mod.path,
        scope_qual,
        target_expr,
        dependencies,
        &tables.profile_paths,
    );
    for cand in tables
        .by_qual
        .get(qual.as_str())
        .into_iter()
        .flatten()
        .copied()
        .filter(|n| n.kind == crate::models::tags::NodeKind::Macro)
    {
        if cand.path == owner_mod.path || is_crate_visible(cand, &owner_mod.qualname) {
            out.push(cand);
        }
    }
    let Some((mod_expr, mac_name)) = target_expr.rsplit_once("::") else {
        return;
    };
    let mod_qual = resolve_qualified_path(
        &owner_mod.path,
        scope_qual,
        mod_expr,
        dependencies,
        &tables.profile_paths,
    );
    collect_forwarded_macros(
        tables,
        forwarding,
        owner_mod,
        mod_qual.as_str(),
        mac_name,
        out,
    );
    if mod_expr == "crate" {
        out.extend(
            crate_exported_macros
                .get(&(owner_crate_root, mac_name))
                .into_iter()
                .flatten()
                .copied(),
        );
    }
}

pub(in crate::linker::rust) fn required_full_facts(
    facts: &dyn crate::models::FactsLookup,
    affected: &std::collections::BTreeSet<String>,
    catalog: &[(&str, &str)],
) -> std::collections::BTreeSet<String> {
    let workspaces: hashbrown::HashSet<_> = facts
        .iter_facts()
        .filter(|(path, facts)| {
            affected.contains(*path)
                && facts
                    .nodes
                    .iter()
                    .any(|node| node.language == crate::models::tags::LanguageId::Rust)
                && facts.references.iter().any(|reference| {
                    reference.kind == "calls"
                        && (reference.expression.contains('.')
                            || reference.expression.contains("::"))
                })
        })
        .map(|(path, _)| languages::workspace_path(path).0)
        .collect();
    catalog
        .iter()
        .filter(|(path, language)| {
            *language == "rust" && workspaces.contains(languages::workspace_path(path).0)
        })
        .map(|(path, _)| (*path).to_owned())
        .collect()
}

pub(super) fn resolve_type<'a>(
    facts: &'a Facts,
    scope: &Node,
    name: &str,
    tables: &RustMemberBuildTables<'a>,
    forwarding: &RustForwarding<'a>,
    dependencies: &DependencyRegistry,
) -> Option<&'a Node> {
    if name.is_empty() || name.contains(['<', '>', '&', '[', '(', '!']) {
        return None;
    }
    let module = facts
        .nodes
        .iter()
        .filter(|node| {
            node.path == scope.path
                && node.language == crate::models::tags::LanguageId::Rust
                && matches!(node.kind.as_str(), "module" | "module_declaration")
                && (scope.qualname == node.qualname
                    || scope
                        .qualname
                        .strip_prefix(node.qualname.as_str())
                        .is_some_and(|suffix| suffix.starts_with('.')))
        })
        .max_by_key(|node| node.qualname.len())
        .or_else(|| {
            facts.nodes.iter().find(|node| {
                node.kind == crate::models::tags::NodeKind::Module
                    && node.language == crate::models::tags::LanguageId::Rust
            })
        })?;
    let workspace = languages::workspace_path(&scope.path).0;
    let pick_unique = |qualified: &str| -> Option<&'a Node> {
        tables
            .by_qual
            .get(qualified)
            .and_then(|nodes| pick_unique_type(nodes, workspace))
    };
    let resolve_path = |path: &str| {
        resolve_qualified_path(
            &scope.path,
            &module.qualname,
            path,
            dependencies,
            &tables.profile_paths,
        )
    };

    let is_inline_submodule = facts.nodes.iter().any(|node| {
        node.path == scope.path
            && node.language == crate::models::tags::LanguageId::Rust
            && node.kind == crate::models::tags::NodeKind::Module
            && node.id != module.id
            && module.qualname.starts_with(&format!("{}.", node.qualname))
    });
    let scoped_imports = is_inline_submodule || scope.id != module.id;
    let local_imports = |alias: &str| -> Vec<_> {
        if !scoped_imports {
            return Vec::new();
        }
        facts
            .references
            .iter()
            .filter(|reference| {
                reference.kind == "imports"
                    && (reference.source == scope.id || reference.source == module.id)
                    && reference.alias.as_deref() == Some(alias)
            })
            .collect()
    };

    if let Some((head, tail)) = name.split_once("::") {
        return resolve_qualified_type_name(
            (scope, module, workspace),
            (head, tail, name),
            &local_imports(head),
            (tables, forwarding, dependencies),
        );
    }

    if let Some(found) = pick_unique(&format!("{}.{name}", module.qualname)) {
        return Some(found);
    }
    let mut ancestor = scope.qualname.as_str();
    while let Some((parent, _)) = ancestor.rsplit_once('.') {
        if parent.len() <= module.qualname.len() {
            break;
        }
        if let Some(found) = pick_unique(&format!("{parent}.{name}")) {
            return Some(found);
        }
        ancestor = parent;
    }
    if let Some(found) = (!is_inline_submodule)
        .then(|| {
            pick_unique_type(
                forwarding.targets(module, name, &module.qualname),
                workspace,
            )
        })
        .flatten()
    {
        return Some(found);
    }
    match local_imports(name).as_slice() {
        [import] => pick_unique(&resolve_path(import.module.as_deref()?)),
        _ => None,
    }
}

fn resolve_qualified_type_name<'a>(
    (scope, module, workspace): (&Node, &Node, &str),
    (head, tail, name): (&str, &str, &str),
    imports: &[&crate::models::Reference],
    (tables, forwarding, dependencies): (
        &RustMemberBuildTables<'a>,
        &RustForwarding<'a>,
        &DependencyRegistry,
    ),
) -> Option<&'a Node> {
    let reexported = |providers: &[&'a Node], member_tail: &str| {
        let mut found: Vec<&'a Node> = providers
            .iter()
            .flat_map(|provider| {
                forwarding.resolve_path(
                    provider,
                    member_tail,
                    &module.qualname,
                    Some(&tables.by_qual),
                )
            })
            .collect();
        found.sort_by_key(|node| node.id.as_str());
        found.dedup_by_key(|node| node.id.as_str());
        pick_unique_type(&found, workspace)
    };
    let providers: Vec<&'a Node> = forwarding
        .targets(module, head, &module.qualname)
        .iter()
        .copied()
        .filter(|provider| is_module_scope(provider))
        .collect();
    if let Some(found) = reexported(&providers, &tail.replace("::", ".")) {
        return Some(found);
    }
    let qualified = match imports {
        [] => resolve_qualified_path(
            &scope.path,
            &module.qualname,
            name,
            dependencies,
            &tables.profile_paths,
        ),
        [import] => resolve_qualified_path(
            &scope.path,
            &module.qualname,
            &format!("{}::{tail}", import.module.as_deref()?),
            dependencies,
            &tables.profile_paths,
        ),
        _ => return None,
    };
    if let Some(found) = tables
        .by_qual
        .get(qualified.as_str())
        .and_then(|nodes| pick_unique_type(nodes, workspace))
    {
        return Some(found);
    }
    let mut cursor = qualified.as_str();
    while let Some((mod_ns, _)) = cursor.rsplit_once('.') {
        let providers = tables
            .modules_by_ns
            .get(mod_ns)
            .map_or(&[][..], Vec::as_slice);
        if let Some(found) = reexported(providers, &qualified[mod_ns.len() + 1..]) {
            return Some(found);
        }
        cursor = mod_ns;
    }
    None
}

fn pick_unique_type<'a>(nodes: &[&'a Node], workspace: &str) -> Option<&'a Node> {
    let mut candidates = nodes.iter().copied().filter(|node| {
        languages::workspace_path(&node.path).0 == workspace
            && matches!(node.kind.as_str(), "struct" | "enum" | "trait" | "type")
    });
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}
