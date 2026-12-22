//! Dead-tail reachability facts: unreachable and test-only production callables plus dangling internal calls.

mod graph;
mod nodes;
mod reachability;
mod roots;
mod types;

use super::types::{normalize_scope, page_bounds};
use crate::db::{paging, reader::selectors as reader};
use acdd_core::response::QueryOptions;
use anyhow::Result;
pub(crate) use graph::decode_local_facts;
use graph::load_dead_tails_graph;
use reachability::{collect_dangling_calls, collect_test_reachability, compute_prod_live};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
pub(crate) use types::{DeadTailsNode, DeadTailsReport};

#[derive(Serialize)]
struct DeadTailNodeDto<'a> {
    id: &'a str,
    name: &'a str,
    qualname: &'a str,
    kind: &'a str,
    path: &'a str,
    line: i64,
    end_line: i64,
    lines: i64,
}

impl<'a> DeadTailNodeDto<'a> {
    fn from_node(node: &'a DeadTailsNode, lines: i64) -> Self {
        Self {
            id: &node.id,
            name: &node.name,
            qualname: &node.qualname,
            kind: node.kind.as_str(),
            path: &node.path,
            line: node.line,
            end_line: node.end_line,
            lines,
        }
    }
}

#[derive(Serialize)]
struct TestCallerPreviewDto<'a> {
    id: &'a str,
    name: &'a str,
    qualname: &'a str,
    path: &'a str,
    line: i64,
}

#[derive(Serialize)]
struct PhantomTestedItemDto<'a> {
    #[serde(flatten)]
    node: DeadTailNodeDto<'a>,
    test_caller_count: usize,
    test_callers: Vec<TestCallerPreviewDto<'a>>,
}

#[derive(Serialize)]
struct DeadTailItemDto<'a> {
    #[serde(flatten)]
    node: DeadTailNodeDto<'a>,
    dead_callees_count: usize,
}

#[derive(Serialize)]
struct DanglingCallDto<'a> {
    path: &'a str,
    symbol: &'a str,
    kind: &'a str,
    resolution: &'a str,
}

#[derive(Serialize)]
struct DeadTailsSummaryDto {
    phantom_tested_count: usize,
    dead_tails_count: usize,
    dangling_calls_count: usize,
}

#[derive(Serialize)]
struct DeadTailsResponseDto<'a> {
    operation: &'static str,
    scope: Option<&'a str>,
    generation: &'a str,
    summary: DeadTailsSummaryDto,
    phantom_tested: Value,
    dead_tails: Value,
    dangling_calls: Value,
}

/// Identifies dead tails, phantom-tested production callables, and unresolved internal calls.
pub(crate) fn dead_tails_paged(
    conn: &Connection,
    target: Option<&str>,
    path: Option<&str>,
    options: &QueryOptions,
) -> Result<Value> {
    let generation = paging::generation(conn, options)?;
    let scope = normalize_scope(target, path, "target")?;
    let report = collect_dead_tails_with_root(conn, &scope, None)?;

    let (phantom_count, phantom_slice) = page_bounds(&report.phantom_nodes, options);
    let phantom_items = phantom_slice
        .iter()
        .map(|&(nh, lines)| {
            let node = &report.nodes[&nh];
            let mut caller_nodes: Vec<&DeadTailsNode> = report
                .test_callers
                .get(&node.hash)
                .map(|hashes| hashes.iter().filter_map(|h| report.nodes.get(h)).collect())
                .unwrap_or_default();
            caller_nodes.sort_by(|a, b| {
                a.path
                    .cmp(&b.path)
                    .then_with(|| a.line.cmp(&b.line))
                    .then_with(|| a.id.cmp(&b.id))
            });
            let test_caller_count = caller_nodes.len();
            let test_callers = caller_nodes
                .into_iter()
                .take(5)
                .map(|c| TestCallerPreviewDto {
                    id: &c.id,
                    name: &c.name,
                    qualname: &c.qualname,
                    path: &c.path,
                    line: c.line,
                })
                .collect();
            serde_json::to_value(PhantomTestedItemDto {
                node: DeadTailNodeDto::from_node(node, lines),
                test_caller_count,
                test_callers,
            })
        })
        .collect::<serde_json::Result<Vec<_>>>()?;
    let phantom_page = paging::value(phantom_items, phantom_count, options, &generation);

    let (dead_tails_count, dead_tails_slice) = page_bounds(&report.dead_tail_nodes, options);
    let dead_tail_items = dead_tails_slice
        .iter()
        .map(|&(nh, lines)| {
            let node = &report.nodes[&nh];
            let dead_callees_count = report.fwd.get(&node.hash).map_or(0, |callees| {
                callees.iter().filter(|c| report.dead.contains(*c)).count()
            });
            serde_json::to_value(DeadTailItemDto {
                node: DeadTailNodeDto::from_node(node, lines),
                dead_callees_count,
            })
        })
        .collect::<serde_json::Result<Vec<_>>>()?;
    let dead_tails_page = paging::value(dead_tail_items, dead_tails_count, options, &generation);

    let (dangling_calls_count, dangling_slice) = page_bounds(&report.dangling, options);
    let dangling_items = dangling_slice
        .iter()
        .map(|d| {
            serde_json::to_value(DanglingCallDto {
                path: &d.path,
                symbol: &d.symbol,
                kind: &d.kind,
                resolution: &d.resolution,
            })
        })
        .collect::<serde_json::Result<Vec<_>>>()?;
    let dangling_page = paging::value(dangling_items, dangling_calls_count, options, &generation);

    Ok(serde_json::to_value(DeadTailsResponseDto {
        operation: "dead_tails",
        scope: (!scope.is_empty()).then_some(scope.as_str()),
        generation: &generation,
        summary: DeadTailsSummaryDto {
            phantom_tested_count: phantom_count,
            dead_tails_count,
            dangling_calls_count,
        },
        phantom_tested: phantom_page,
        dead_tails: dead_tails_page,
        dangling_calls: dangling_page,
    })?)
}

/// Every node hash reachable (directly or transitively) from any test node, reusing the dead-tails reachability graph.
pub(crate) fn test_reachable_hashes(
    conn: &Connection,
    workspace_root: Option<&Path>,
) -> Result<HashSet<i64>> {
    let graph = load_dead_tails_graph(conn, workspace_root)?;
    Ok(collect_test_reachability(&graph, None)
        .into_keys()
        .collect())
}

/// Production callables that no production root reaches.
pub(crate) fn unreachable_hashes(
    conn: &Connection,
    workspace_root: Option<&Path>,
) -> Result<HashSet<i64>> {
    Ok(unreachable_in(&load_dead_tails_graph(
        conn,
        workspace_root,
    )?))
}

fn unreachable_in(graph: &types::DeadTailsGraph) -> HashSet<i64> {
    let (prod_live, _) = compute_prod_live(graph, &graph.roots);
    graph.candidates.difference(&prod_live).copied().collect()
}

pub(crate) fn collect_dead_tails_with_root(
    conn: &Connection,
    scope: &str,
    workspace_root: Option<&Path>,
) -> Result<DeadTailsReport> {
    let (lower, upper) = reader::path_bounds(scope);
    let graph = load_dead_tails_graph(conn, workspace_root)?;
    let (entry_live, entry_parents) = compute_prod_live(&graph, &graph.entry_roots);
    let dead = unreachable_in(&graph);
    let test_callers = collect_test_reachability(&graph, Some(&dead));

    let in_scope = |p: &str| -> bool {
        scope.is_empty() || p == scope || (p >= lower.as_str() && p < upper.as_str())
    };

    let mut phantom_nodes: Vec<(i64, i64)> = Vec::new();
    let mut dead_tail_nodes: Vec<(i64, i64)> = Vec::new();

    for &nh in &dead {
        let Some(node) = graph.nodes.get(&nh) else {
            continue;
        };
        // A callable nested in a dead one is part of that outer dead root, not another finding.
        if !in_scope(&node.path)
            || graph
                .enclosing
                .get(&nh)
                .is_some_and(|outer| dead.contains(outer))
        {
            continue;
        }
        let lines = (node.end_line - node.line + 1).max(1);
        if test_callers.contains_key(&nh) {
            phantom_nodes.push((nh, lines));
        } else {
            dead_tail_nodes.push((nh, lines));
        }
    }

    let sort_nodes = |a: &(i64, i64), b: &(i64, i64)| {
        let na = &graph.nodes[&a.0];
        let nb = &graph.nodes[&b.0];
        b.1.cmp(&a.1)
            .then_with(|| na.path.cmp(&nb.path))
            .then_with(|| na.line.cmp(&nb.line))
            .then_with(|| na.id.cmp(&nb.id))
    };
    phantom_nodes.sort_by(sort_nodes);
    dead_tail_nodes.sort_by(sort_nodes);

    let dangling = collect_dangling_calls(conn, scope, &lower, &upper, &graph)?;

    Ok(DeadTailsReport {
        nodes: graph.nodes,
        fwd: graph.fwd,
        entry_live,
        entry_parents,
        dead,
        test_callers,
        phantom_nodes,
        dead_tail_nodes,
        dangling,
    })
}
