//! Trait-in-scope visibility (glob and named imports) for Rust member tables.

use super::name_resolution::{resolve_type, RustMemberBuildTables};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::linker::rust::forwarding::{resolve_qualified_path, RustForwarding};
use crate::models::{Facts, Node};
use hashbrown::{HashMap, HashSet};

fn collect_glob_visible_traits<'a>(
    module: &'a Node,
    import_scope: &'a Node,
    target_expr: &str,
    tables: &RustMemberBuildTables<'a>,
    forwarding: &RustForwarding<'a>,
    dependencies: &DependencyRegistry,
    visible_traits: &mut HashMap<&'a str, HashSet<&'a str>>,
) {
    let target_ns = resolve_qualified_path(
        &module.path,
        &import_scope.qualname,
        target_expr.strip_suffix('*').unwrap_or(target_expr),
        dependencies,
        &tables.profile_paths,
    );
    let entry = visible_traits.entry(&module.path).or_default();
    if let Some(providers) = tables.modules_by_ns.get(target_ns.as_str()) {
        for provider in providers {
            for (_, targets) in forwarding.visible_bindings(provider, &module.qualname) {
                entry.extend(
                    targets
                        .iter()
                        .filter(|target| target.kind == crate::models::tags::NodeKind::Trait)
                        .map(|target| target.id.as_str()),
                );
            }
        }
        return;
    }
    let Some(traits_in_ns) = tables.traits_by_parent_qual.get(target_ns.as_str()) else {
        return;
    };
    entry.extend(
        traits_in_ns
            .iter()
            .filter(|target| {
                target.path == module.path
                    || target.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) == true
            })
            .map(|target| target.id.as_str()),
    );
}

pub(super) fn collect_file_visible_traits<'a>(
    facts: &'a Facts,
    module: &'a Node,
    tables: &RustMemberBuildTables<'a>,
    forwarding: &RustForwarding<'a>,
    dependencies: &DependencyRegistry,
    visible_traits: &mut HashMap<&'a str, HashSet<&'a str>>,
) {
    for import in facts
        .references
        .iter()
        .filter(|reference| reference.kind == "imports")
    {
        let import_scope = tables
            .by_id
            .get(import.source.as_str())
            .copied()
            .unwrap_or(module);
        if import.alias.as_deref() == Some("*") {
            let target_expr = import.module.as_deref().unwrap_or(&import.expression);
            collect_glob_visible_traits(
                module,
                import_scope,
                target_expr,
                tables,
                forwarding,
                dependencies,
                visible_traits,
            );
            continue;
        }
        let Some(name) = import.alias.as_deref() else {
            continue;
        };
        if let Some(target) =
            resolve_type(facts, import_scope, name, tables, forwarding, dependencies)
                .filter(|node| node.kind == crate::models::tags::NodeKind::Trait)
        {
            visible_traits
                .entry(&module.path)
                .or_default()
                .insert(&target.id);
        }
    }
    for node in &facts.nodes {
        if node.kind == crate::models::tags::NodeKind::Trait
            && node
                .qualname
                .rsplit_once('.')
                .is_some_and(|(scope, _)| scope == module.qualname)
        {
            visible_traits
                .entry(&node.path)
                .or_default()
                .insert(&node.id);
        }
    }
}
