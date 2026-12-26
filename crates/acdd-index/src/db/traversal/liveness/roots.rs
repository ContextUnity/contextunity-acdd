//! Reachability roots that no call edge proves: manifests, subclasses, planned seams, and overrides.

use super::super::callable_roles::CallableRoles;
use super::types::{LivenessNode, RootReason, RootReasons};
use crate::languages::dependency_registry::registry::ManifestEntrypoint;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{syntax_for_language, workspace_path};
use crate::models::tags::NodeKind;
use acdd_core::path_policy::normalize_rel_path;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

pub(super) fn seed_subclass_entrypoints(
    nodes: &HashMap<i64, LivenessNode>,
    contains_children: &HashMap<i64, Vec<i64>>,
    inherit_edges: &[(i64, i64)],
    rules_by_ws: &HashMap<&str, (HashSet<String>, HashSet<&str>)>,
    candidates: &HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) {
    if rules_by_ws.values().all(|(eps, _)| eps.is_empty()) {
        return;
    }
    let matches_ep = |ws: &str, name: &str| {
        rules_by_ws.get(ws).is_some_and(|(eps, _)| {
            eps.iter()
                .any(|ep| DependencyRegistry::symbol_name_matches(name, ep))
        })
    };
    let mut active: HashSet<i64> = HashSet::new();
    for (&h, n) in nodes {
        let Some(raw) = n.bases_raw.as_deref() else {
            continue;
        };
        let ws = workspace_path(&n.path).0;
        let trimmed = raw.trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | ' '));
        if trimmed
            .split(',')
            .filter_map(|p| p.split(['[', ':']).next())
            .any(|b| !b.trim().is_empty() && matches_ep(ws, b.trim()))
        {
            active.insert(h);
        }
    }
    for &(src, dst) in inherit_edges {
        if let Some(s) = nodes.get(&src) {
            let ws = workspace_path(&s.path).0;
            if nodes
                .get(&dst)
                .is_some_and(|d| matches_ep(ws, &d.name) || matches_ep(ws, &d.qualname))
            {
                active.insert(src);
            }
        }
    }
    while inherit_edges.iter().fold(false, |ch, &(s, d)| {
        ch | (active.contains(&d) && active.insert(s))
    }) {}
    for cls in active {
        if let Some(children) = contains_children.get(&cls) {
            for &c in children.iter().filter(|c| candidates.contains(c)) {
                roots.entry(c).or_default().insert(RootReason::Entrypoint);
            }
        }
    }
}

fn seed_colon_manifest_entrypoint(
    entry: &ManifestEntrypoint,
    mod_part: &str,
    callable: &str,
    by_path: &HashMap<&str, Vec<&LivenessNode>>,
    candidates: &HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) {
    let mod_path = mod_part.replace('.', "/");
    let init_path = format!("{mod_path}/__init__");
    for (path, pnodes) in by_path {
        let matches = entry.relative_path(path).is_some_and(|rel| {
            let stem = rel
                .strip_prefix("src/")
                .unwrap_or(rel)
                .rsplit_once('.')
                .map_or(rel, |(s, _)| s);
            stem == mod_path || stem == init_path
        });
        if !matches {
            continue;
        }
        for n in pnodes
            .iter()
            .filter(|n| candidates.contains(&n.hash) && n.name == callable)
        {
            roots
                .entry(n.hash)
                .or_default()
                .insert(RootReason::Entrypoint);
        }
    }
}

fn seed_file_manifest_entrypoint(
    entry: &ManifestEntrypoint,
    by_path: &HashMap<&str, Vec<&LivenessNode>>,
    candidates: &HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) {
    let Some(target_rel) = normalize_rel_path(entry.target.trim()) else {
        return;
    };
    let full = if entry.scope.is_empty() {
        target_rel
    } else {
        format!("{}/{target_rel}", entry.scope)
    };
    let Some(pnodes) = by_path.get(full.as_str()) else {
        return;
    };
    let exports: Vec<_> = pnodes
        .iter()
        .filter(|n| n.kind == NodeKind::Module.as_str())
        .flat_map(|n| &n.exports_raw)
        .collect();
    let value_exports = exports.iter().filter(|e| !e.type_only);
    let has_star = value_exports.clone().any(|e| e.star);
    let names: HashSet<&str> = value_exports
        .flat_map(|e| {
            [
                e.local.as_deref(),
                Some(e.name.as_str()).filter(|n| !n.is_empty()),
            ]
        })
        .flatten()
        .collect();
    for n in pnodes.iter().filter(|n| {
        candidates.contains(&n.hash)
            && if exports.is_empty() {
                n.flags.is_public
            } else {
                (has_star && n.flags.is_public) || names.contains(n.name.as_str())
            }
    }) {
        roots
            .entry(n.hash)
            .or_default()
            .insert(RootReason::Entrypoint);
    }
}

pub(super) fn seed_manifest_entrypoints(
    nodes: &HashMap<i64, LivenessNode>,
    dep_registry: &DependencyRegistry,
    candidates: &HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) {
    if dep_registry.manifest_entrypoints().is_empty() {
        return;
    }
    let mut by_path: HashMap<&str, Vec<&LivenessNode>> = HashMap::new();
    for node in nodes.values() {
        by_path.entry(node.path.as_str()).or_default().push(node);
    }
    for entry in dep_registry.manifest_entrypoints() {
        if let Some((mod_part, callable)) = entry.target.split_once(':') {
            seed_colon_manifest_entrypoint(entry, mod_part, callable, &by_path, candidates, roots);
        } else {
            seed_file_manifest_entrypoint(entry, &by_path, candidates, roots);
        }
    }
}

pub(super) fn seed_planned_seams(
    conn: &Connection,
    nodes: &HashMap<i64, LivenessNode>,
    doc_edges: &[(i64, i64)],
    candidates: &HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) -> Result<()> {
    let mut planned_syms = HashSet::new();
    let mut planned_docs = HashSet::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT d.path, d.referenced_symbols, n.node_hash FROM doc_sections d JOIN nodes n ON n.id = d.doc_id WHERE json_extract(n.details, '$.status') = 'planned' AND {}",
        crate::db::schema::not_archived_sql("d.path")
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        planned_docs.insert(row.get::<_, i64>(2)?);
        if let Ok(refs) = serde_json::from_str::<Vec<String>>(&row.get::<_, String>(1)?) {
            planned_syms.extend(refs.into_iter().filter(|s| !s.is_empty()));
        }
    }
    for &(src, dst) in doc_edges {
        if planned_docs.contains(&src) && candidates.contains(&dst) {
            roots
                .entry(dst)
                .or_default()
                .insert(RootReason::PlannedSeam);
        }
    }
    if !planned_syms.is_empty() {
        for &c in candidates {
            if let Some(n) = nodes.get(&c) {
                if planned_syms.iter().any(|s| {
                    n.id == *s
                        || DependencyRegistry::symbol_name_matches(&n.name, s)
                        || DependencyRegistry::symbol_name_matches(&n.qualname, s)
                }) {
                    roots.entry(c).or_default().insert(RootReason::PlannedSeam);
                }
            }
        }
    }
    Ok(())
}

/// Roots the methods of a class with a base that neither the workspace declares nor a framework
/// manifest models: the external library may call them as overrides (`logging.Handler.emit`,
/// `Protocol` members). The class's profile says which bases and member names are open to that.
pub(super) fn seed_external_base_overrides(
    nodes: &HashMap<i64, LivenessNode>,
    contains_children: &HashMap<i64, Vec<i64>>,
    inherit_edges: &[(i64, i64)],
    candidates: &HashSet<i64>,
    rules_by_ws: &HashMap<&str, (HashSet<String>, HashSet<&str>)>,
    callable_roles: &mut CallableRoles,
    roots: &mut HashMap<i64, RootReasons>,
) {
    let mut workspace_bases: HashMap<i64, HashSet<&str>> = HashMap::new();
    for (class, base) in inherit_edges {
        if let Some(base) = nodes.get(base) {
            workspace_bases
                .entry(*class)
                .or_default()
                .insert(base.name.as_str());
        }
    }
    for (hash, node) in nodes {
        let Some(raw) = node.bases_raw.as_deref() else {
            continue;
        };
        let modeled = rules_by_ws
            .get(workspace_path(&node.path).0)
            .map(|(_, m)| m);
        let syntax = syntax_for_language(&node.language);
        let external: Vec<&str> = raw
            .trim_matches(|c| matches!(c, '(' | ')' | ' '))
            .split(',')
            .filter_map(|base| base.split(['[', '=']).next())
            .map(str::trim)
            .filter(|base| !base.is_empty() && *base != "metaclass")
            .map(|base| syntax.last(base))
            .filter(|name| {
                !modeled.is_some_and(|m| m.contains(name))
                    && !workspace_bases
                        .get(hash)
                        .is_some_and(|names| names.contains(name))
            })
            .collect();
        let Some(profile) = crate::languages::by_id(&node.language) else {
            continue;
        };
        let overridable = |child: &&i64| {
            candidates.contains(child)
                && nodes.get(child).is_some_and(|member| {
                    external
                        .iter()
                        .any(|base| profile.is_open_override(base, &member.name))
                })
        };
        if let Some(children) = contains_children.get(hash) {
            for &c in children.iter().filter(overridable) {
                callable_roles.mark_external_override(c);
                roots
                    .entry(c)
                    .or_default()
                    .insert(RootReason::ContractMember);
            }
        }
    }
}
