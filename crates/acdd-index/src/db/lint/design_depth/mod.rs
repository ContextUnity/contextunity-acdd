//! Built-in language-agnostic design-depth lint evaluators over indexed graph facts.

use super::types::{LintIndexData, LintViolation};
use crate::db::cycles::kosaraju_cycle_sccs;
use acdd_core::lint::{DesignDepthConfig, LintCategory};
use anyhow::Result;
use petgraph::graphmap::DiGraphMap;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

pub(super) const RULE_TANGLE: &str = "arch.design_depth.tangle";
pub(super) const RULE_SHALLOW_MODULE: &str = "arch.design_depth.shallow_module";
pub(super) const RULE_WIDE_DIRECTORY: &str = "arch.design_depth.wide_directory";
pub(super) const RULE_FIELD_LEAK: &str = "arch.design_depth.field_leak";

const PREVIEW_CAP: usize = 8;
const DIR_PREVIEW_CAP: usize = 12;

pub(super) fn collect_design_depth_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &DesignDepthConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    if !cfg.enabled {
        return Ok(());
    }
    if cfg.is_rule_enabled(RULE_WIDE_DIRECTORY) {
        collect_wide_directory(index, cfg, violations);
    }
    let need_graph = cfg.is_rule_enabled(RULE_TANGLE)
        || cfg.is_rule_enabled(RULE_SHALLOW_MODULE)
        || cfg.is_rule_enabled(RULE_FIELD_LEAK);
    if !need_graph {
        return Ok(());
    }
    let _ = index.ensure_nodes(conn)?;
    let _ = index.ensure_edges(conn)?;
    let nodes = index.nodes.as_ref().expect("nodes initialized");
    let edges = index.edges.as_deref().expect("edges initialized");

    if cfg.is_rule_enabled(RULE_TANGLE) {
        collect_tangles(index, nodes, edges, cfg, violations);
    }
    if cfg.is_rule_enabled(RULE_SHALLOW_MODULE) {
        collect_shallow_modules(index, nodes, edges, cfg, violations);
    }
    if cfg.is_rule_enabled(RULE_FIELD_LEAK) {
        collect_field_leaks(index, nodes, edges, cfg, violations);
    }
    Ok(())
}

fn is_source_language(lang: &str) -> bool {
    !matches!(
        lang,
        "markdown" | "toml" | "yaml" | "json" | "text" | "plaintext"
    )
}

fn is_node_excluded(index: &LintIndexData, node: &super::types::IndexedNode) -> bool {
    node.is_test
        || node.generated
        || index.is_test_location(&node.path, node.line)
        || index.scope.is_excluded_linked_workspace(&node.path)
}

fn edge_nodes<'a>(
    index: &LintIndexData,
    nodes: &'a HashMap<i64, super::types::IndexedNode>,
    edge: &super::types::IndexedEdge,
) -> Option<(&'a super::types::IndexedNode, &'a super::types::IndexedNode)> {
    let (src, dst) = (nodes.get(&edge.src_hash)?, nodes.get(&edge.dst_hash)?);
    if is_node_excluded(index, src) || is_node_excluded(index, dst) {
        return None;
    }
    Some((src, dst))
}

fn format_preview(items: &[String], cap: usize) -> String {
    let shown: Vec<&str> = items.iter().take(cap).map(String::as_str).collect();
    if items.len() > cap {
        format!("{} (+{} more)", shown.join(", "), items.len() - cap)
    } else {
        shown.join(", ")
    }
}

fn push_violation(
    violations: &mut Vec<LintViolation>,
    cfg: &DesignDepthConfig,
    rule_id: &str,
    loc: (String, Option<usize>, Option<String>, Option<String>),
    message: String,
    suggestion: &str,
) {
    let (path, line, symbol, target) = loc;
    violations.push(LintViolation {
        category: LintCategory::Arch,
        rule_id: rule_id.to_owned(),
        severity: cfg.severity,
        path,
        line,
        message,
        invariant: cfg.invariant.clone(),
        rule_source: None,
        symbol,
        target,
        suggestion: Some(suggestion.to_owned()),
        fix: None,
    });
}

fn collect_tangles(
    index: &LintIndexData,
    nodes: &HashMap<i64, super::types::IndexedNode>,
    edges: &[super::types::IndexedEdge],
    cfg: &DesignDepthConfig,
    violations: &mut Vec<LintViolation>,
) {
    let mut graph = DiGraphMap::<i64, ()>::new();
    for edge in edges {
        if !matches!(edge.kind.as_str(), "calls" | "references") {
            continue;
        }
        let Some((src, dst)) = edge_nodes(index, nodes, edge) else {
            continue;
        };
        if matches!(
            src.kind.as_str(),
            "document" | "invariant" | "table" | "module" | "module_declaration" | "namespace"
        ) || matches!(
            dst.kind.as_str(),
            "document" | "invariant" | "table" | "module" | "module_declaration" | "namespace"
        ) {
            continue;
        }
        graph.add_edge(src.hash, dst.hash, ());
    }

    for comp in kosaraju_cycle_sccs(&graph) {
        let mut members: Vec<&super::types::IndexedNode> =
            comp.iter().filter_map(|h| nodes.get(h)).collect();
        if members.is_empty() || !members.iter().any(|n| index.scope.in_scope(&n.path)) {
            continue;
        }
        members.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then_with(|| a.line.cmp(&b.line))
                .then_with(|| a.id.cmp(&b.id))
        });
        let modules: BTreeSet<&str> = members.iter().map(|n| n.path.as_str()).collect();
        if modules.len() <= 1 && members.len() <= cfg.tangle_max_members {
            continue;
        }
        let rep = members[0];
        let labels: Vec<String> = members
            .iter()
            .map(|n| format!("{} ({})", n.name, n.path))
            .collect();
        push_violation(
            violations,
            cfg,
            RULE_TANGLE,
            (rep.path.clone(), Some(rep.line), Some(rep.id.clone()), None),
            format!(
                "symbol tangle of {} symbols across {} module(s): [{}]",
                members.len(),
                modules.len(),
                format_preview(&labels, PREVIEW_CAP)
            ),
            "Break mutual dependencies by extracting an acyclic shared seam or unifying cohesive helpers.",
        );
    }
}

fn collect_shallow_modules(
    index: &LintIndexData,
    nodes: &HashMap<i64, super::types::IndexedNode>,
    edges: &[super::types::IndexedEdge],
    cfg: &DesignDepthConfig,
    violations: &mut Vec<LintViolation>,
) {
    let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut inbound_calls: HashMap<i64, Vec<i64>> = HashMap::new();
    for edge in edges {
        let Some((src, dst)) = edge_nodes(index, nodes, edge) else {
            continue;
        };
        match edge.kind.as_str() {
            "contains" => children.entry(src.hash).or_default().push(dst.hash),
            "calls" => inbound_calls.entry(dst.hash).or_default().push(src.hash),
            _ => {}
        }
    }

    let mut modules: Vec<&super::types::IndexedNode> = nodes
        .values()
        .filter(|n| {
            matches!(n.kind.as_str(), "module" | "namespace")
                && !is_node_excluded(index, n)
                && index.scope.in_scope(&n.path)
                && index.file_language(&n.path).is_some_and(is_source_language)
        })
        .collect();
    modules.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.id.cmp(&b.id))
    });

    for module in modules {
        let mut subtree = HashSet::new();
        let mut queue = VecDeque::new();
        subtree.insert(module.hash);
        queue.push_back(module.hash);
        while let Some(cur) = queue.pop_front() {
            if let Some(kids) = children.get(&cur) {
                for &kid in kids {
                    if subtree.insert(kid) {
                        queue.push_back(kid);
                    }
                }
            }
        }
        let mut shown_names = Vec::new();
        let mut hidden_count = 0usize;
        for &member_hash in &subtree {
            if member_hash == module.hash {
                continue;
            }
            let Some(member) = nodes.get(&member_hash) else {
                continue;
            };
            if !matches!(member.kind.as_str(), "function" | "method") {
                continue;
            }
            let is_shown = inbound_calls
                .get(&member_hash)
                .is_some_and(|callers| callers.iter().any(|c| !subtree.contains(c)));
            if is_shown {
                shown_names.push(member.name.clone());
            } else {
                hidden_count += 1;
            }
        }
        let shown_count = shown_names.len();
        if shown_count > cfg.shallow_module_min_external_fns && hidden_count <= shown_count {
            shown_names.sort();
            push_violation(
                violations,
                cfg,
                RULE_SHALLOW_MODULE,
                (module.path.clone(), Some(module.line), Some(module.id.clone()), None),
                format!(
                    "shallow module '{}' exposes {} externally called functions while hiding {}: [{}]",
                    module.name,
                    shown_count,
                    hidden_count,
                    format_preview(&shown_names, PREVIEW_CAP)
                ),
                "Deepen the module behind a narrower facade or merge pass-through helpers.",
            );
        }
    }
}

fn collect_wide_directory(
    index: &LintIndexData,
    cfg: &DesignDepthConfig,
    violations: &mut Vec<LintViolation>,
) {
    let mut dir_entries: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (path, file) in &index.files {
        if file.is_test
            || index.is_file_test(path)
            || index.scope.is_excluded_linked_workspace(path)
            || !file.language.as_deref().is_some_and(is_source_language)
        {
            continue;
        }
        let mut cur = path.as_str();
        let mut first = true;
        while let Some((parent, name)) = cur.rsplit_once('/') {
            let entry = if first {
                name.to_owned()
            } else {
                format!("{name}/")
            };
            dir_entries
                .entry(parent.to_owned())
                .or_default()
                .insert(entry);
            cur = parent;
            first = false;
        }
        let root_entry = if first {
            cur.to_owned()
        } else {
            format!("{cur}/")
        };
        dir_entries
            .entry(String::new())
            .or_default()
            .insert(root_entry);
    }

    for (dir, entries) in dir_entries {
        if entries.len() <= cfg.wide_directory_max_entries || !index.scope.in_scope(&dir) {
            continue;
        }
        let display_dir = if dir.is_empty() { "." } else { dir.as_str() };
        let sorted: Vec<String> = entries.into_iter().collect();
        push_violation(
            violations,
            cfg,
            RULE_WIDE_DIRECTORY,
            (
                display_dir.to_owned(),
                None,
                Some(display_dir.to_owned()),
                None,
            ),
            format!(
                "wide directory '{}' has {} source entries (max {}): [{}]",
                display_dir,
                sorted.len(),
                cfg.wide_directory_max_entries,
                format_preview(&sorted, DIR_PREVIEW_CAP)
            ),
            "Group related files into cohesive subdirectories.",
        );
    }
}

fn collect_field_leaks(
    index: &LintIndexData,
    nodes: &HashMap<i64, super::types::IndexedNode>,
    edges: &[super::types::IndexedEdge],
    cfg: &DesignDepthConfig,
    violations: &mut Vec<LintViolation>,
) {
    let mut field_owner: HashMap<i64, i64> = HashMap::new();
    let mut direct_type_methods: HashSet<(i64, i64)> = HashSet::new();
    for edge in edges {
        if edge.kind != "contains" {
            continue;
        }
        let Some((src, dst)) = edge_nodes(index, nodes, edge) else {
            continue;
        };
        if matches!(src.kind.as_str(), "struct" | "class" | "enum" | "component") {
            if dst.kind == "field" {
                field_owner.insert(dst.hash, src.hash);
            } else if matches!(dst.kind.as_str(), "method" | "function") {
                direct_type_methods.insert((src.hash, dst.hash));
            }
        }
    }

    for edge in edges {
        if edge.kind != "mutates" || !index.scope.in_scope(&edge.path) {
            continue;
        }
        let (Some(caller), Some(field)) = (nodes.get(&edge.src_hash), nodes.get(&edge.dst_hash))
        else {
            continue;
        };
        let Some(&owner_hash) = field_owner.get(&field.hash) else {
            continue;
        };
        let Some(owner) = nodes.get(&owner_hash) else {
            continue;
        };
        if is_node_excluded(index, caller)
            || is_node_excluded(index, field)
            || is_node_excluded(index, owner)
        {
            continue;
        }
        let receiver_base = caller
            .receiver_type
            .as_deref()
            .map(|r| r.split('<').next().unwrap_or(r).trim());
        let is_own_method = caller.hash == owner.hash
            || direct_type_methods.contains(&(owner.hash, caller.hash))
            || (caller.path == owner.path && receiver_base == Some(owner.name.as_str()))
            || receiver_base == Some(owner.qualname.as_str())
            || caller
                .qualname
                .strip_prefix(&owner.qualname)
                .is_some_and(|rest| rest.starts_with('.'));
        if is_own_method {
            continue;
        }
        if !cfg.field_leak_guarded_types.is_empty()
            && !cfg.field_leak_guarded_types.iter().any(|g| {
                owner.name == *g
                    || owner.qualname == *g
                    || owner.id == *g
                    || owner.path.starts_with(g.as_str())
            })
        {
            continue;
        }
        push_violation(
            violations,
            cfg,
            RULE_FIELD_LEAK,
            (
                edge.path.clone(),
                Some(edge.line),
                Some(field.id.clone()),
                Some(owner.id.clone()),
            ),
            format!(
                "field leak: '{}' mutates field '{}.{}' outside '{}' methods",
                caller.name, owner.name, field.name, owner.name
            ),
            "Encapsulate field mutation behind a method on the owning type.",
        );
    }
}
