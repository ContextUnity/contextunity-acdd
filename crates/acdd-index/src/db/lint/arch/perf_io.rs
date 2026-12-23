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

/// A call site that reaches an I/O sink whose loop context could not be determined.
pub(in crate::db::lint) struct UnknownLoopSite {
    pub(in crate::db::lint) path: String,
    pub(in crate::db::lint) line: usize,
    pub(in crate::db::lint) reason: &'static str,
}

fn is_production_node(index: &LintIndexData, node: &IndexedNode) -> bool {
    !node.is_test && !index.file_role(&node.path).is_archive() && !index.is_file_test(&node.path)
}

fn push_unknown_site(
    index: &LintIndexData,
    caller: &IndexedNode,
    line: usize,
    reason: &'static str,
    partial: &mut Vec<UnknownLoopSite>,
) {
    if index.scope.in_scope(&caller.path) && !index.is_test_location(&caller.path, line) {
        partial.push(UnknownLoopSite {
            path: caller.path.clone(),
            line,
            reason,
        });
    }
}

fn collect_direct_external_sinks<'a>(
    index: &'a LintIndexData,
    externals: &'a [crate::db::lint::types::ExternalOccurrence],
    sinks: &[Vec<&str>],
    reach: &mut SinkReach<'a>,
    partial: &mut Vec<UnknownLoopSite>,
) -> Vec<(&'a IndexedNode, usize, &'a str)> {
    let mut direct = Vec::new();
    for ext in externals {
        let symbol = ext.display_symbol();
        let segments = normalize_external_symbol_segments(symbol);
        if !sinks.contains(&segments) {
            continue;
        }
        let Some(caller) =
            InLoopIndex::external_caller(index, ext, None).filter(|n| is_production_node(index, n))
        else {
            continue;
        };
        reach.sinks.entry(caller.hash).or_insert(symbol);
        let line = ext.line.unwrap_or(caller.line);
        match ext.in_loop {
            Some(true) => direct.push((caller, line, symbol)),
            Some(false) => {}
            None => push_unknown_site(
                index,
                caller,
                line,
                "unrecorded external loop context",
                partial,
            ),
        }
    }
    direct
}

/// Reports loop-body I/O of the in-scope production code; returns concrete in-scope unknown-loop-context call sites
/// that lead to a sink (partial coverage: such a site is never counted as clean).
pub(in crate::db::lint) fn collect_perf_io_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    (arch, root): (&ArchitectureConfig, Option<&Path>),
    out: &mut Vec<LintViolation>,
) -> Result<Vec<UnknownLoopSite>> {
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
        return Ok(Vec::new());
    };
    let in_loop = InLoopIndex::load(index);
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
    let mut partial = Vec::new();
    let direct = collect_direct_external_sinks(index, externals, &sinks, &mut reach, &mut partial);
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
        if !is_production_node(index, caller) || !edge.is_confident() {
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
            None if in_loop.has_unknown_site(caller.hash, callee.hash) => push_unknown_site(
                index,
                caller,
                edge.line,
                "unrecorded call occurrence",
                &mut partial,
            ),
            None => {}
        }
    }
    Ok(partial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::lint::eval::populate_eval_db;
    use crate::db::lint::{evaluate_lint, LintCategory, LintRequest};
    use crate::languages::dependency_registry::DependencyRegistry;
    use crate::linker::link_compact_with_typed_registry;
    use crate::models::tags::LanguageId;
    use crate::typed_facts::TypedFacts;
    use acdd_core::response::QueryOptions;
    use std::collections::BTreeMap;

    fn build_in_memory_db(files: &[(&str, LanguageId, &str)]) -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        let registry = DependencyRegistry::bundled_framework_rules();
        let mut facts = BTreeMap::new();
        let mut file_langs = Vec::new();
        for &(path, lang, src) in files {
            let extracted = crate::ast::extract(path, lang.as_str(), src).expect("extract source");
            facts.insert(path.to_owned(), TypedFacts::from_public(extracted));
            file_langs.push((path.to_owned(), lang.as_str().to_owned(), false));
        }
        let graph = link_compact_with_typed_registry(&facts, None, None, &registry);
        populate_eval_db(&mut conn, &file_langs, &facts, &graph).unwrap();
        crate::db::commitments::write_metadata(
            &conn,
            crate::db::commitments::MetadataKey::OutputRoot,
            "test-gen",
        )
        .unwrap();
        conn
    }

    #[test]
    fn reference_in_loop_matrix_handles_callbacks_past_cap_and_actionable_partial_sites() {
        let mut many_calls = String::from("pub fn past_cap(paths: &[&str]) {\n");
        for i in 0..135 {
            many_calls.push_str(&format!("    let _ = helper({i});\n"));
        }
        many_calls.push_str(
            "    paths.iter().for_each(|p| { let _ = std::fs::read_to_string(p); });\n}\n\
             fn helper(n: usize) -> usize { n }\n",
        );

        let cases = [
            (
                "loop_callback_callable_arg",
                "src/sample.rs",
                LanguageId::Rust,
                "fn read_one(p: &&str) -> Option<String> { std::fs::read_to_string(p).ok() }\n\
                 pub fn bad(paths: &[&str]) { let _ = paths.iter().filter_map(read_one).count(); }\n",
                1usize,
            ),
            (
                "non_loop_callback_callable_arg",
                "src/sample.rs",
                LanguageId::Rust,
                "fn read_one() -> String { std::fs::read_to_string(\"a\").unwrap_or_default() }\n\
                 pub fn ok(opt: Option<String>) -> String { opt.unwrap_or_else(read_one) }\n",
                0usize,
            ),
            (
                "loop_callback_past_call_site_cap",
                "src/sample.rs",
                LanguageId::Rust,
                many_calls.as_str(),
                1usize,
            ),
            (
                "ts_constructor_in_loop_io",
                "app/loader.ts",
                LanguageId::Typescript,
                "import fs from \"fs\";\nexport class Loader {\n    constructor(paths: string[]) {\n        for (const p of paths) {\n            fs.readFileSync(p, \"utf8\");\n        }\n    }\n}\n",
                1usize,
            ),
        ];

        let page = QueryOptions::resolve(
            &acdd_core::response::ResponsePolicy::default(),
            Some(50),
            0,
            None,
            None,
        )
        .unwrap();
        let rule_ids = [BuiltinRuleId::PerfNoIoInLoop.as_str().to_owned()];
        for (label, path, lang, source, expected_violations) in cases {
            let conn = build_in_memory_db(&[(path, lang, source)]);
            let report = evaluate_lint(
                &conn,
                &LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(&[LintCategory::Arch]),
                    rule_ids: Some(&rule_ids),
                    minimum_severity: Some(acdd_lint::LintSeverity::Warn),
                    architecture: None,
                    workspace_root: None,
                    page: &page,
                },
                None,
            )
            .unwrap();
            assert_eq!(
                report.violations.len(),
                expected_violations,
                "case={label} violations={:?}",
                report.violations
            );
            assert!(
                report.partial_rules.is_empty(),
                "case={label} unexpected partial_rules={:?}",
                report
                    .partial_rules
                    .iter()
                    .map(|p| (&p.rule_id, &p.reason))
                    .collect::<Vec<_>>()
            );
        }

        // Genuine partial site: delete `edge_occurrences` for an in-scope and an out-of-scope caller
        // reaching an I/O sink, and verify only the in-scope site appears with concrete `path:line (reason)`.
        let conn = build_in_memory_db(&[
            (
                "src/in_scope.rs",
                LanguageId::Rust,
                "fn sink(p: &str) { let _ = std::fs::read_to_string(p); }\n\
                 pub fn caller(p: &str) { sink(p); }\n",
            ),
            (
                "src/out_of_scope.rs",
                LanguageId::Rust,
                "fn sink(p: &str) { let _ = std::fs::read_to_string(p); }\n\
                 pub fn caller(p: &str) { sink(p); }\n",
            ),
        ]);
        conn.execute("DELETE FROM edge_occurrences", []).unwrap();
        let report = evaluate_lint(
            &conn,
            &LintRequest {
                target: Some("src/in_scope.rs"),
                paths: None,
                categories: Some(&[LintCategory::Arch]),
                rule_ids: Some(&rule_ids),
                minimum_severity: Some(acdd_lint::LintSeverity::Warn),
                architecture: None,
                workspace_root: None,
                page: &page,
            },
            None,
        )
        .unwrap();
        assert_eq!(report.partial_rules.len(), 1);
        let reason = &report.partial_rules[0].reason;
        assert!(
            reason.contains("src/in_scope.rs:2 (unrecorded call occurrence)"),
            "expected concrete in-scope site in reason, got: {reason}"
        );
        assert!(
            !reason.contains("out_of_scope.rs"),
            "out-of-scope site must not be included in partial reason, got: {reason}"
        );
    }
}
