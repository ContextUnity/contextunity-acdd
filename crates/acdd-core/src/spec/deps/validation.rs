//! Intra-spec DAG and cross-spec dependency cycle validation.

use super::resolver::{DepValidationIssue, ExternalDepResolver};
use crate::config::{load_checkout_adapter, Adapter};
use crate::errors::{ErrorCode, DIAG_ITEM_DEPENDENCY_UNKNOWN};
use crate::fs::workspace_paths::canonical_root;
use crate::spec::discovery::repos::{resolve_linked_workspace_root, resolve_spec_repositories};
use crate::spec::discovery::workspace::collect_workspace_specs;
use crate::spec::document::SpecDocument;
use crate::spec::overlay::DepRuntimeLookup;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

/// Kahn topological sort over local item edges; `true` when some item is never released.
fn local_dag_has_cycle(adj: &BTreeMap<&str, Vec<&str>>) -> bool {
    let mut indegree: BTreeMap<&str, usize> = adj.keys().map(|&k| (k, 0)).collect();
    for &nxt in adj.values().flatten() {
        *indegree.entry(nxt).or_insert(0) += 1;
    }
    let mut queue: VecDeque<&str> = indegree
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(&k, _)| k)
        .collect();
    let mut visited = 0usize;
    while let Some(cur) = queue.pop_front() {
        visited += 1;
        for &nxt in adj.get(cur).into_iter().flatten() {
            if let Some(deg) = indegree.get_mut(nxt) {
                *deg -= 1;
                if *deg == 0 {
                    queue.push_back(nxt);
                }
            }
        }
    }
    visited != adj.len()
}

/// Validate intra-spec task DAG (`unknown local task_ref`, self-dependency, and cycles)
/// plus external task and spec-level `depends_on` references using `overlay`.
pub fn validate_spec_dependencies(
    root: &Path,
    adapter: &Adapter,
    overlay: &dyn DepRuntimeLookup,
    doc: &SpecDocument,
    active_specs: &[SpecDocument],
) -> Vec<DepValidationIssue> {
    let mut issues = Vec::new();
    let mut resolver = ExternalDepResolver::new(root, adapter, overlay, doc, active_specs);

    // 1. Validate intra-spec item/task DAG and external item.depends_on entries.
    let all_items: Vec<(&str, &[String], &str)> = doc
        .tasks
        .iter()
        .map(|t| (t.task_ref.as_str(), t.depends_on.as_slice(), "task"))
        .chain(doc.items.values().flatten().map(|item| {
            (
                item.item_ref.as_str(),
                item.depends_on.as_slice(),
                item.item.as_str(),
            )
        }))
        .collect();
    let local_item_refs: BTreeSet<&str> = all_items.iter().map(|&(r, _, _)| r).collect();
    let mut adj: BTreeMap<&str, Vec<&str>> =
        local_item_refs.iter().map(|&r| (r, Vec::new())).collect();
    for &(item_ref, deps, kind) in &all_items {
        for dep_raw in deps {
            let trimmed = dep_raw.trim();
            match resolver.check_item_dep(kind, item_ref, trimmed, &local_item_refs) {
                Ok(true) => adj.entry(trimmed).or_default().push(item_ref),
                Ok(false) => {}
                Err(issue) => issues.push(issue),
            }
        }
    }
    if local_dag_has_cycle(&adj) {
        issues.push(DepValidationIssue::new(
            ErrorCode::SpecSchemaInvalid,
            format!("spec '{}' task dependency graph contains a cycle", doc.id),
        ));
    }

    // 2. Validate spec-level `doc.depends_on` entries and cross-spec cycles.
    for dep_raw in &doc.depends_on {
        let trimmed = dep_raw.trim();
        if trimmed.is_empty() {
            issues.push(
                DepValidationIssue::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!("spec '{}' has an empty depends_on entry", doc.id),
                )
                .with_diag_code(DIAG_ITEM_DEPENDENCY_UNKNOWN),
            );
        } else if let Err(err) = resolver.validate(trimmed, false) {
            issues.push(DepValidationIssue::from_err(&err, err.to_string()));
        }
    }

    if has_cross_spec_cycle(root, &resolver.linked_workspaces, doc, active_specs) {
        issues.push(DepValidationIssue::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "spec '{}' depends_on forms a cross-spec dependency cycle",
                doc.id
            ),
        ));
    }

    issues
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct DepGraphNode {
    ws_root: PathBuf,
    spec_id: crate::contracts::ids::SpecId,
    task_ref: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DfsColor {
    Visiting,
    Visited,
}

struct WsGraphEntry {
    linked_workspaces: BTreeMap<String, PathBuf>,
    specs: BTreeMap<String, SpecDocument>,
}

fn parse_dep_node(
    current_ws: &Path,
    ws_linked: &BTreeMap<String, PathBuf>,
    spec_repos: &BTreeMap<String, PathBuf>,
    default_spec: &SpecDocument,
    raw: &str,
    allow_bare_task: bool,
) -> Option<DepGraphNode> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (target_ws, target_str, allow_bare) =
        if let Some((ws_alias, rest)) = trimmed.split_once('/') {
            let resolved =
                resolve_linked_workspace_root(ws_alias, trimmed, ws_linked, spec_repos).ok()?; // allow-discard: unresolved alias returns None to caller
            let canon = canonical_root(&resolved).unwrap_or(resolved); // allow-discard: fall back to uncanonicalized workspace path
            (canon, rest.trim(), false)
        } else {
            (current_ws.to_path_buf(), trimmed, allow_bare_task)
        };
    if target_str.is_empty() {
        return None;
    }
    if let Some((spec_part, item_part)) = target_str
        .split_once(':')
        .or_else(|| target_str.split_once('#'))
    {
        let s = spec_part.trim();
        let t = item_part.trim();
        if s.is_empty() || t.is_empty() {
            return None;
        }
        Some(DepGraphNode {
            ws_root: target_ws,
            spec_id: crate::contracts::ids::SpecId::new(s).ok()?,
            task_ref: Some(t.to_owned()),
        })
    } else if allow_bare && default_spec.item_status(target_str).is_some() {
        Some(DepGraphNode {
            ws_root: target_ws,
            spec_id: crate::contracts::ids::SpecId::new(&default_spec.id).ok()?,
            task_ref: Some(target_str.to_owned()),
        })
    } else {
        Some(DepGraphNode {
            ws_root: target_ws,
            spec_id: crate::contracts::ids::SpecId::new(target_str).ok()?,
            task_ref: None,
        })
    }
}

fn ensure_ws_graph_entry<'a>(
    ws_cache: &'a mut BTreeMap<PathBuf, WsGraphEntry>,
    ws_root: &Path,
) -> Option<&'a WsGraphEntry> {
    if !ws_cache.contains_key(ws_root) {
        let adapter = load_checkout_adapter(ws_root).ok()?; // allow-discard: unreadable linked checkout skips cycle graph entry
        let linked = adapter
            .linked_workspaces
            .into_iter()
            .map(|lw| (lw.name, lw.path))
            .collect();
        let scan = collect_workspace_specs(ws_root, &adapter.specs);
        let mut specs = BTreeMap::new();
        for s in scan.specs {
            specs.insert(s.doc.id.clone(), s.doc);
        }
        ws_cache.insert(
            ws_root.to_path_buf(),
            WsGraphEntry {
                linked_workspaces: linked,
                specs,
            },
        );
    }
    ws_cache.get(ws_root)
}

fn has_cross_spec_cycle(
    primary_root: &Path,
    linked_workspaces: &BTreeMap<String, PathBuf>,
    doc: &SpecDocument,
    active_specs: &[SpecDocument],
) -> bool {
    let primary_key = canonical_root(primary_root).unwrap_or_else(|_| primary_root.to_path_buf()); // allow-discard: fall back to raw path for cycle key
    let mut primary_specs = BTreeMap::new();
    for s in active_specs {
        primary_specs.insert(s.id.clone(), s.clone());
    }
    primary_specs.insert(doc.id.clone(), doc.clone());

    let mut ws_cache: BTreeMap<PathBuf, WsGraphEntry> = BTreeMap::new();
    ws_cache.insert(
        primary_key.clone(),
        WsGraphEntry {
            linked_workspaces: linked_workspaces.clone(),
            specs: primary_specs,
        },
    );

    let mut color: BTreeMap<DepGraphNode, DfsColor> = BTreeMap::new();
    let mut stack: Vec<DepGraphNode> = Vec::new();

    fn dfs(
        node: DepGraphNode,
        ws_cache: &mut BTreeMap<PathBuf, WsGraphEntry>,
        color: &mut BTreeMap<DepGraphNode, DfsColor>,
        stack: &mut Vec<DepGraphNode>,
    ) -> bool {
        if let Some(&c) = color.get(&node) {
            if c == DfsColor::Visiting {
                if let Some(pos) = stack.iter().position(|n| n == &node) {
                    let cycle_slice = &stack[pos..];
                    let first = &cycle_slice[0];
                    if cycle_slice
                        .iter()
                        .any(|n| (&n.ws_root, &n.spec_id) != (&first.ws_root, &first.spec_id))
                    {
                        return true;
                    }
                }
            }
            return false;
        }
        color.insert(node.clone(), DfsColor::Visiting);
        stack.push(node.clone());

        let loaded = ensure_ws_graph_entry(ws_cache, &node.ws_root).and_then(|entry| {
            entry
                .specs
                .get(node.spec_id.as_str())
                .cloned()
                .map(|spec_doc| (entry.linked_workspaces.clone(), spec_doc))
        });
        if let Some((ws_linked, spec_doc)) = loaded {
            for next in collect_dep_graph_neighbors(&node, &ws_linked, &spec_doc) {
                if dfs(next, ws_cache, color, stack) {
                    return true;
                }
            }
        }

        stack.pop();
        color.insert(node, DfsColor::Visited);
        false
    }

    fn collect_dep_graph_neighbors(
        node: &DepGraphNode,
        ws_linked: &BTreeMap<String, PathBuf>,
        spec_doc: &SpecDocument,
    ) -> Vec<DepGraphNode> {
        let repos = resolve_spec_repositories(&node.ws_root, spec_doc);
        let mut neighbors: Vec<DepGraphNode> = spec_doc
            .depends_on
            .iter()
            .filter_map(|raw| {
                parse_dep_node(&node.ws_root, ws_linked, &repos, spec_doc, raw, false)
            })
            .collect();
        let matching_deps: Vec<&[String]> = match &node.task_ref {
            Some(t_ref) => spec_doc.item_depends_on(t_ref).into_iter().collect(),
            None => spec_doc
                .tasks
                .iter()
                .map(|t| t.depends_on.as_slice())
                .chain(
                    spec_doc
                        .items
                        .values()
                        .flatten()
                        .map(|item| item.depends_on.as_slice()),
                )
                .collect(),
        };
        for raw in matching_deps.into_iter().flatten() {
            if let Some(target) =
                parse_dep_node(&node.ws_root, ws_linked, &repos, spec_doc, raw, true)
            {
                neighbors.push(target);
            }
        }
        neighbors
    }

    let Ok(doc_spec_id) = crate::contracts::ids::SpecId::new(&doc.id) else {
        return false;
    };
    let mut seeds = vec![DepGraphNode {
        ws_root: primary_key.clone(),
        spec_id: doc_spec_id.clone(),
        task_ref: None,
    }];
    for item_ref in doc.all_item_refs() {
        seeds.push(DepGraphNode {
            ws_root: primary_key.clone(),
            spec_id: doc_spec_id.clone(),
            task_ref: Some(item_ref.to_owned()),
        });
    }

    for seed in seeds {
        if dfs(seed, &mut ws_cache, &mut color, &mut stack) {
            return true;
        }
    }
    false
}
