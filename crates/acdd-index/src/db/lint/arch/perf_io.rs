//! `perf.no_io_in_loop`: a loop-body call that reaches an I/O sink declared by the framework manifests (`io_sinks`),
//! directly or through up to `max_hops` calls. Sinks are manifest data, never language branches here.

use super::edges::InLoopIndex;
use crate::db::lint::types::{IndexedNode, LintIndexData, LintViolation};
use crate::languages::dependency_registry::DependencyRegistry;
use acdd_core::contracts::facts::EdgeKind;
use acdd_lint::{
    normalize_external_symbol_segments, ArchitectureConfig, BuiltinRuleId, RuleOption,
};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Calls from a callable to the I/O sink it reaches, and the callable holding that sink call.
#[derive(Clone, Copy)]
struct IoReach<'a> {
    hops: usize,
    holder: &'a IndexedNode,
    sink: &'a str,
}

/// Call graph and sink facts read once per run; reach results are memoized per start callable.
struct SinkReach<'a> {
    nodes: &'a HashMap<i64, IndexedNode>,
    callees: HashMap<i64, Vec<i64>>,
    /// First sink call of each callable: its symbol.
    sinks: HashMap<i64, &'a str>,
    /// Callee hops a start callable may spend: `max_hops` minus the loop call itself.
    budget: usize,
    memo: HashMap<i64, Option<IoReach<'a>>>,
}

impl<'a> SinkReach<'a> {
    /// The nearest sink reachable from `start` within the budget (breadth-first, so hop counts are shortest).
    fn reach(&mut self, start: i64) -> Option<IoReach<'a>> {
        if let Some(known) = self.memo.get(&start) {
            return *known;
        }
        let mut seen = HashSet::from([start]);
        let mut level = vec![start];
        let mut found = None;
        for hops in 1..=self.budget {
            let hit = level
                .iter()
                .find_map(|hash| Some((*hash, *self.sinks.get(hash)?)));
            if let Some((hash, sink)) = hit {
                found = Some(IoReach {
                    hops,
                    holder: &self.nodes[&hash],
                    sink,
                });
                break;
            }
            let next = level
                .iter()
                .flat_map(|hash| self.callees.get(hash).into_iter().flatten());
            level = next
                .filter(|callee| seen.insert(**callee))
                .copied()
                .collect();
        }
        self.memo.insert(start, found);
        found
    }
}

/// Reports loop-body I/O of the in-scope production code; returns how many in-loop-unknown call sites lead to a sink
/// (partial coverage: such a site is never counted as clean).
pub(in crate::db::lint) fn collect_perf_io_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    (arch, root): (&ArchitectureConfig, Option<&Path>),
    out: &mut Vec<LintViolation>,
) -> Result<usize> {
    let fallback;
    let registry = match index.dependency_registry(conn, root) {
        Some(registry) => registry,
        None => {
            fallback = DependencyRegistry::bundled_framework_rules();
            &fallback
        }
    };
    let io_sinks = registry.io_sinks();
    let sinks: Vec<Vec<&str>> = io_sinks
        .iter()
        .map(|s| normalize_external_symbol_segments(s))
        .collect();
    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    index.ensure_external(conn)?;
    index.ensure_call_occurrences(conn)?;
    let index = &*index;
    let (Some(nodes), Some(edges), Some(externals)) =
        (&index.nodes, &index.edges, &index.external_occurrences)
    else {
        return Ok(0);
    };
    let in_loop = InLoopIndex::load(conn, index)?;
    let production = |node: &IndexedNode| {
        !node.is_test
            && !index.file_role(&node.path).is_archive()
            && !index.is_file_test(&node.path)
    };
    let mut reach = SinkReach {
        nodes,
        callees: HashMap::new(),
        sinks: HashMap::new(),
        budget: arch
            .settings
            .rule(BuiltinRuleId::PerfNoIoInLoop)
            .limit(RuleOption::MaxHops)
            - 1,
        memo: HashMap::new(),
    };
    let mut direct = Vec::new();
    let mut partial = 0;
    for ext in externals {
        let symbol = ext.display_symbol();
        let segments = normalize_external_symbol_segments(symbol);
        if !sinks.contains(&segments) {
            continue;
        }
        let Some(caller) = in_loop
            .external_caller(index, ext, None)
            .filter(|n| production(n))
        else {
            continue;
        };
        reach.sinks.entry(caller.hash).or_insert(symbol);
        if in_loop.external_caller(index, ext, Some(true)).is_some() {
            direct.push((caller, ext.line.unwrap_or(caller.line), symbol));
        } else if in_loop.external_caller(index, ext, Some(false)).is_none() {
            partial += 1;
        }
    }
    for edge in edges
        .iter()
        .filter(|e| matches!(e.kind, EdgeKind::Calls | EdgeKind::PossibleCalls) && e.is_confident())
    {
        reach
            .callees
            .entry(edge.src_hash)
            .or_default()
            .push(edge.dst_hash);
    }
    let mut report =
        |caller: &IndexedNode, line: usize, (via, reached): (Option<&IndexedNode>, IoReach<'_>)| {
            if !index.scope.in_scope(&caller.path) || index.is_test_location(&caller.path, line) {
                return;
            }
            let hop_note =
                via.map_or_else(
                    || {
                        format!(
                            "'{}' calls I/O sink '{}' in a loop",
                            caller.qualname, reached.sink
                        )
                    },
                    |via| {
                        format!(
                "'{}' calls '{}' in a loop, which reaches I/O sink '{}' in '{}' ({} calls)",
                caller.qualname, via.qualname, reached.sink, reached.holder.qualname, reached.hops
            )
                    },
                );
            let decl = BuiltinRuleId::PerfNoIoInLoop.decl();
            out.push(LintViolation {
                category: decl.category,
                rule_id: LintViolation::static_rule_id(BuiltinRuleId::PerfNoIoInLoop.as_str()),
                path: caller.path.clone(),
                line: Some(line),
                message: hop_note,
                symbol: Some(reached.sink.to_owned()),
                target: Some(reached.holder.path.clone()),
                suggestion: Some(decl.fix.to_owned()),
                fix: Some(decl.fix.to_owned()),
                caller: Some(caller.qualname.clone()),
                via: via.map(|via| via.qualname.clone()),
                ..Default::default()
            });
        };
    for (caller, line, sink) in direct {
        report(
            caller,
            line,
            (
                None,
                IoReach {
                    hops: 1,
                    holder: caller,
                    sink,
                },
            ),
        );
    }
    let loop_edges = edges
        .iter()
        .filter(|e| matches!(e.kind, EdgeKind::Calls | EdgeKind::PossibleCalls));
    for edge in loop_edges {
        let (Some(caller), Some(callee)) = (nodes.get(&edge.src_hash), nodes.get(&edge.dst_hash))
        else {
            continue;
        };
        if !production(caller) || !edge.is_confident() {
            continue;
        }
        let Some(reached) = reach.reach(callee.hash) else {
            continue;
        };
        match in_loop.matches_edge(caller.hash, callee.hash, true) {
            Some(line) => report(
                caller,
                line,
                (
                    Some(callee),
                    IoReach {
                        hops: reached.hops + 1,
                        ..reached
                    },
                ),
            ),
            None => partial += usize::from(in_loop.has_unknown_site(caller.hash, callee.hash)),
        }
    }
    Ok(partial)
}
