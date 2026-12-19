//! Credits assertions that a changed test file reaches through shared test helpers it calls.

use super::assertion_stats::AssertionStats;
use crate::db::lint::types::{IndexedNode, LintIndexData};
use crate::languages::types::TestVocabulary;
use acdd_core::contracts::facts::{EdgeKind, TestRole};
use std::collections::{HashMap, HashSet};

type Current<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Assertions executed through test-helper calls but absent from the file's own raw count: a same-file helper called
/// `N >= 2` times adds `(N - 1)` extra executions (one body is already in the raw count); a helper in another test
/// file adds `N`. A helper's executions include the helpers it calls in turn. Helpers are the test functions the
/// `Calls` edges reach that are not test cases; `N` counts call occurrences, since the graph keeps one edge per
/// caller/callee pair. Requires `ensure_nodes` and `ensure_edges` to have run.
pub(super) fn helper_credit(
    index: &LintIndexData,
    rel: &str,
    source: &str,
    current: Current<'_>,
    vocabulary: &TestVocabulary,
) -> AssertionStats {
    let mut credit = AssertionStats::default();
    let own: HashSet<i64> = index
        .nodes_by_path
        .as_ref()
        .and_then(|by_path| by_path.get(rel))
        .into_iter()
        .flatten()
        .copied()
        .collect();
    for (callee, calls) in helper_calls(index, &own, rel, (source, vocabulary)) {
        let same_file = callee.path == rel;
        let extra = if same_file {
            calls.saturating_sub(1)
        } else {
            calls
        };
        let mut seen = HashSet::from([callee.hash]);
        credit.add_scaled(&helper_stats(index, callee, current, &mut seen), extra);
    }
    credit
}

/// Test-helper callees of the `callers` nodes with their call-occurrence counts in `source`: those reached by `Calls`
/// edges, plus uniquely named helpers invoked with method syntax (`.name(`), which the graph cannot resolve.
fn helper_calls<'i>(
    index: &'i LintIndexData,
    callers: &HashSet<i64>,
    rel: &str,
    (source, vocabulary): (&str, &TestVocabulary),
) -> Vec<(&'i IndexedNode, usize)> {
    let (Some(nodes), Some(edges)) = (&index.nodes, &index.edges) else {
        return Vec::new();
    };
    let is_helper = |n: &&IndexedNode| {
        n.is_test
            && matches!(n.kind.as_str(), "function" | "method")
            && n.test_role != Some(TestRole::TestCase)
            && (n.path == rel || index.is_file_test(&n.path))
    };
    let mut found: HashMap<i64, &IndexedNode> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && callers.contains(&e.src_hash))
        .filter_map(|e| nodes.get(&e.dst_hash))
        .filter(is_helper)
        .map(|n| (n.hash, n))
        .collect();
    let names = method_names(source);
    let mut by_name: HashMap<&str, Vec<&IndexedNode>> = HashMap::new();
    for n in nodes
        .values()
        .filter(|n| names.contains(n.name.as_str()))
        .filter(is_helper)
    {
        by_name.entry(n.name.as_str()).or_default().push(n);
    }
    found.extend(
        by_name
            .into_values()
            .filter(|v| v.len() == 1)
            .map(|v| (v[0].hash, v[0])),
    );
    found
        .into_values()
        .map(|n| (n, call_sites(source, &n.name, vocabulary.callable_keyword)))
        .filter(|(_, calls)| *calls > 0)
        .collect()
}

/// Identifiers in `source` that are invoked with method syntax (`.name(`).
fn method_names(source: &str) -> HashSet<&str> {
    source
        .split('.')
        .skip(1)
        .filter_map(|tail| {
            let end = tail.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
            (tail[end..].starts_with('(')).then_some(&tail[..end])
        })
        .collect()
}

/// Assertions one execution of `helper` performs: its own body plus the helpers it calls (each node visited once).
fn helper_stats(
    index: &LintIndexData,
    helper: &IndexedNode,
    current: Current<'_>,
    seen: &mut HashSet<i64>,
) -> AssertionStats {
    let (Some(src), Some(vocabulary)) = (
        current(&helper.path),
        crate::languages::for_path(std::path::Path::new(&helper.path))
            .and_then(|p| p.test_vocabulary()),
    ) else {
        return AssertionStats::default();
    };
    let len = helper.end_line.saturating_sub(helper.line) + 1;
    let lines: Vec<&str> = src
        .lines()
        .skip(helper.line.saturating_sub(1))
        .take(len)
        .collect();
    let body = lines.join("\n");
    let mut stats = AssertionStats::from_source(&body, vocabulary);
    let callers = HashSet::from([helper.hash]);
    for (callee, calls) in helper_calls(index, &callers, &helper.path, (&body, vocabulary)) {
        if seen.insert(callee.hash) {
            stats.add_scaled(&helper_stats(index, callee, current, seen), calls);
        }
    }
    stats
}

/// Occurrences of `name(` in `source` that are calls: not part of a longer identifier and not a definition
/// introduced by the language's callable `keyword`.
fn call_sites(source: &str, name: &str, keyword: &str) -> usize {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    source
        .match_indices(&format!("{name}("))
        .filter(|(at, _)| {
            let before = &source[..*at];
            !before.ends_with(is_ident)
                && (keyword.is_empty() || !before.trim_end().ends_with(keyword))
        })
        .count()
}
