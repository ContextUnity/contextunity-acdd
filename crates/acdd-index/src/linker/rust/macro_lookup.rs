use super::resolution::macro_analysis_gap;
use crate::languages::LanguageProfile;
use crate::models::{compact_graph::CompactGraph, Node, Reference};
use acdd_core::contracts::facts::UnresolvedReason;

fn find_macro_in_module<'a>(
    mod_node: &'a Node,
    mod_qualname: &str,
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let direct = format!("{mod_qualname}.{tail}");
    if let Some(m) = semantic_context
        .nodes_in_path(&direct, path)
        .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
    {
        return Some(m);
    }
    let re_imp = semantic_context.imported_alias(mod_node, tail)?;
    match re_imp {
        crate::linker::semantic_context::Imported::Nodes(re_nodes, _, _) => re_nodes
            .iter()
            .copied()
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro),
        crate::linker::semantic_context::Imported::External(target_path, _, _, _) => {
            let re_clean = target_path
                .strip_prefix("crate::")
                .unwrap_or(target_path)
                .replace("::", ".");
            let full_re = format!("{mod_qualname}.{re_clean}");
            semantic_context
                .nodes_in_path(&full_re, path)
                .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
        }
        _ => None,
    }
}

fn collect_macro_scopes(owner: Option<&Node>) -> Vec<&str> {
    let mut scopes = Vec::new();
    if let Some(o) = owner {
        let mut cur = o.qualname.as_str();
        loop {
            scopes.push(cur);
            if let Some((parent, _)) = cur.rsplit_once('.') {
                cur = parent;
            } else {
                break;
            }
        }
    }
    scopes.push("");
    scopes
}

fn find_direct_macro_in_scopes<'a>(
    scopes: &[&str],
    clean: &str,
    head: &str,
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    for scope in scopes {
        let full_name = if scope.is_empty() {
            clean.to_owned()
        } else {
            format!("{scope}.{clean}")
        };
        if let Some(node) = semantic_context
            .nodes_in_path(&full_name, path)
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
        {
            return Some(node);
        }
        if tail.is_empty() {
            continue;
        }
        let mod_name = if scope.is_empty() {
            head.to_string()
        } else {
            format!("{scope}.{head}")
        };
        for mod_node in semantic_context.nodes_in_path(&mod_name, path) {
            if matches!(mod_node.kind.as_str(), "module" | "module_declaration") {
                if let Some(m) =
                    find_macro_in_module(mod_node, &mod_node.qualname, tail, path, semantic_context)
                {
                    return Some(m);
                }
            }
        }
    }
    None
}

fn collect_visible_macro_owners<'a>(
    scopes: &[&str],
    owner: Option<&'a Node>,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Vec<&'a Node> {
    let mut visible_owners: Vec<&Node> = Vec::new();
    if let Some(o) = owner {
        visible_owners.push(o);
    }
    for scope in scopes {
        for n in semantic_context.nodes_in_path(scope, path) {
            if matches!(n.kind.as_str(), "module" | "module_declaration")
                && !visible_owners.iter().any(|v| v.id == n.id)
            {
                visible_owners.push(n);
            }
        }
    }
    visible_owners
}

fn find_macro_in_imported_nodes<'a>(
    nodes: &[&'a Node],
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    if tail.is_empty() {
        return nodes
            .iter()
            .copied()
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro);
    }
    nodes
        .iter()
        .copied()
        .filter(|mod_node| matches!(mod_node.kind.as_str(), "module" | "module_declaration"))
        .find_map(|mod_node| {
            find_macro_in_module(mod_node, &mod_node.qualname, tail, path, semantic_context)
        })
}

fn find_macro_in_external_target<'a>(
    target_path: &str,
    scopes: &[&str],
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let target_clean = target_path
        .strip_prefix("crate::")
        .unwrap_or(target_path)
        .replace("::", ".");
    for scope in scopes {
        let full_target = if scope.is_empty() {
            target_clean.clone()
        } else {
            format!("{scope}.{target_clean}")
        };
        if tail.is_empty() {
            if let Some(m) = semantic_context
                .nodes_in_path(&full_target, path)
                .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
            {
                return Some(m);
            }
            continue;
        }
        let mod_tail = format!("{full_target}.{tail}");
        if let Some(m) = semantic_context
            .nodes_in_path(&mod_tail, path)
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
        {
            return Some(m);
        }
        for mod_node in semantic_context.nodes_in_path(&full_target, path) {
            if let Some(m) =
                find_macro_in_module(mod_node, &full_target, tail, path, semantic_context)
            {
                return Some(m);
            }
        }
    }
    None
}

fn find_imported_macro<'a>(
    scopes: &[&str],
    owner: Option<&'a Node>,
    head: &str,
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let visible_owners = collect_visible_macro_owners(scopes, owner, path, semantic_context);
    for owner_node in visible_owners {
        let Some(imported) = semantic_context.imported_alias(owner_node, head) else {
            continue;
        };
        let matched = match imported {
            crate::linker::semantic_context::Imported::Nodes(nodes, _, _) => {
                find_macro_in_imported_nodes(nodes, tail, path, semantic_context)
            }
            crate::linker::semantic_context::Imported::External(target_path, _, _, _) => {
                find_macro_in_external_target(target_path, scopes, tail, path, semantic_context)
            }
            _ => None,
        };
        if matched.is_some() {
            return matched;
        }
    }
    None
}

pub(super) fn resolve_local_macro_call<'a>(
    profile: Option<&dyn LanguageProfile>,
    reference: &Reference,
    owner: Option<&'a Node>,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
    graph: &mut CompactGraph,
) -> bool {
    let clean = reference.expression.replace("::", ".");
    let (head, tail) = clean.split_once('.').unwrap_or((&clean, ""));
    let scopes = collect_macro_scopes(owner);
    let local_macro =
        find_direct_macro_in_scopes(&scopes, &clean, head, tail, path, semantic_context)
            .or_else(|| find_imported_macro(&scopes, owner, head, tail, path, semantic_context));

    if let Some(target) = local_macro {
        graph.reference_edge(
            path,
            reference,
            target.id.clone(),
            crate::models::tags::EdgeKind::Calls,
            crate::models::tags::EdgeConfidence::Exact,
        );
        graph.reference_coverage(
            path,
            reference,
            "resolved",
            "1 lexically justified candidates; implementor resolved=true, heuristic=false".into(),
        );
        macro_analysis_gap(profile, reference, &[target], path, graph);
        return true;
    }
    if let Some((provider, pack)) =
        crate::languages::programming::rust::macros::library::declarative_macro_classification(
            &reference.expression,
        )
    {
        // A pack that is its own provider is the standard library; others are external crates.
        let reason = if provider == pack {
            UnresolvedReason::LanguageBuiltin
        } else {
            UnresolvedReason::ExternalImportCall
        };
        graph.reference_coverage_reason(path, reference, "external", reason, provider.into());
        return true;
    }
    false
}
