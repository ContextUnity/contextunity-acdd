//! Test-strength rule over persisted `test_facts` and indexed test-to-helper call edges.

use super::integrity_rules::{helper_facts, is_test_helper, report};
use crate::ast::visitor::integrity_facts::TestFacts;
use crate::languages::by_id;
use crate::lint_contract::BuiltinRuleId;
use crate::spectrum::lint::types::{
    CallOccurrences, IndexedEdge, IndexedNode, LintIndexData, LintViolation,
};
use crate::store::lattice::LintLattice;
use acdd_core::contracts::facts::{EdgeKind, TestRole};
use anyhow::Result;
use std::collections::{HashMap, HashSet};

type ResolvedCalls<'a> = HashSet<(i64, usize, &'a str)>;

struct TestStrengthContext<'a> {
    facts_by_id: &'a HashMap<String, TestFacts>,
    helper_calls: &'a HashMap<i64, Vec<i64>>,
    resolved_calls: &'a ResolvedCalls<'a>,
    nodes: &'a HashMap<i64, IndexedNode>,
}

fn has_test_facts(language: &str) -> bool {
    by_id(language)
        .and_then(|p| p.syntax_grammar_spec())
        .and_then(|s| s.test_facts)
        .is_some()
}

/// Reports test cases with no assertions, presence-only assertions (after transitive helper credit),
/// or wall-clock sleeps (directly or in a reached test helper, reported once at the sleep line).
pub(crate) fn collect_test_strength_violations(
    conn: &dyn LintLattice,
    index: &mut LintIndexData,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    index.ensure_call_occurrences(conn)?;
    let (Some(nodes), Some(edges), Some(occurrences)) =
        (&index.nodes, &index.edges, &index.call_occurrences)
    else {
        return Ok(());
    };
    let test_ids: Vec<&str> = nodes
        .values()
        .filter(|n| !n.generated && (n.is_test || index.is_file_test(&n.path)))
        .map(|n| n.id.as_str())
        .collect();
    if test_ids.is_empty() {
        return Ok(());
    }
    let facts_by_id = helper_facts(conn, &test_ids)?;
    let (helper_calls, resolved_calls) = build_call_indexes(index, nodes, edges, occurrences);
    let ctx = TestStrengthContext {
        facts_by_id: &facts_by_id,
        helper_calls: &helper_calls,
        resolved_calls: &resolved_calls,
        nodes,
    };
    let mut reported_sleeps: HashSet<(String, usize)> = HashSet::new();
    let tests = nodes.values().filter(|n| {
        !n.generated
            && n.is_test
            && n.test_role == Some(TestRole::TestCase)
            && index.scope.in_scope(&n.path)
            && n.language.is_some_and(|l| has_test_facts(l.as_str()))
    });
    for test in tests {
        evaluate_test_case(test, &ctx, &mut reported_sleeps, violations);
    }
    Ok(())
}

/// Builds test->helper adjacency and per-`(src_hash, line, dst_name)` resolved call lookup in one pass.
fn build_call_indexes<'a>(
    index: &LintIndexData,
    nodes: &'a HashMap<i64, IndexedNode>,
    edges: &[IndexedEdge],
    occurrences: &CallOccurrences,
) -> (HashMap<i64, Vec<i64>>, ResolvedCalls<'a>) {
    let mut helper_calls: HashMap<i64, Vec<i64>> = HashMap::new();
    for edge in edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.is_confident())
    {
        let (Some(src), Some(dst)) = (nodes.get(&edge.src_hash), nodes.get(&edge.dst_hash)) else {
            continue;
        };
        let src_is_test = !src.generated && (src.is_test || index.is_file_test(&src.path));
        if src_is_test && is_test_helper(dst, index) {
            helper_calls.entry(src.hash).or_default().push(dst.hash);
        }
    }
    let mut resolved_calls: ResolvedCalls<'a> = HashSet::new();
    for (&(src_hash, dst_hash), spots) in occurrences {
        let Some(dst) = nodes.get(&dst_hash) else {
            continue;
        };
        for &(_, line, _) in spots {
            resolved_calls.insert((src_hash, line, dst.name.as_str()));
        }
    }
    (helper_calls, resolved_calls)
}

fn verified_candidate_count(
    owner_hash: i64,
    facts: &TestFacts,
    resolved_calls: &ResolvedCalls<'_>,
) -> usize {
    facts
        .candidates
        .iter()
        .filter(|c| !resolved_calls.contains(&(owner_hash, c.line, c.callee.as_str())))
        .count()
}

fn evaluate_test_case(
    test: &IndexedNode,
    ctx: &TestStrengthContext<'_>,
    reported_sleeps: &mut HashSet<(String, usize)>,
    violations: &mut Vec<LintViolation>,
) {
    let mut credited = ctx.facts_by_id.get(&test.id).cloned().unwrap_or_default();
    let mut verified_candidates =
        verified_candidate_count(test.hash, &credited, ctx.resolved_calls);
    report_sleeps(test, &credited, reported_sleeps, violations);
    for helper in reached_helpers(test.hash, ctx.helper_calls, ctx.nodes) {
        if let Some(facts) = ctx.facts_by_id.get(&helper.id) {
            credited.credit(facts);
            verified_candidates += verified_candidate_count(helper.hash, facts, ctx.resolved_calls);
            report_sleeps(helper, facts, reported_sleeps, violations);
        }
    }
    let id = (test.path.clone(), test.qualname.clone());
    let value_assertions = credited.strict + credited.other + verified_candidates;
    let rule = BuiltinRuleId::SyntaxTestStrength;
    if value_assertions + credited.presence == 0 {
        let msg = format!("test '{}' has no assertions", test.qualname);
        report(violations, rule, (&id, test.line), msg);
    } else if value_assertions == 0 {
        let msg = format!(
            "test '{}' only has presence/success assertions ({} presence)",
            test.qualname, credited.presence
        );
        report(violations, rule, (&id, test.line), msg);
    }
}

/// Every helper `test` reaches transitively over `calls`, each once.
fn reached_helpers<'a>(
    test: i64,
    calls: &HashMap<i64, Vec<i64>>,
    nodes: &'a HashMap<i64, IndexedNode>,
) -> Vec<&'a IndexedNode> {
    let mut visited = HashSet::from([test]);
    let mut stack = calls.get(&test).cloned().unwrap_or_default();
    let mut reached = Vec::new();
    while let Some(helper) = stack.pop() {
        if visited.insert(helper) {
            reached.extend(nodes.get(&helper));
            stack.extend(calls.get(&helper).into_iter().flatten());
        }
    }
    reached
}

fn report_sleeps(
    owner: &IndexedNode,
    facts: &TestFacts,
    seen: &mut HashSet<(String, usize)>,
    violations: &mut Vec<LintViolation>,
) {
    let id = (owner.path.clone(), owner.qualname.clone());
    for &line in &facts.sleep_lines {
        if seen.insert((owner.path.clone(), line)) {
            let msg = format!("test code '{}' uses a wall-clock sleep", owner.qualname);
            report(
                violations,
                BuiltinRuleId::SyntaxTestStrength,
                (&id, line),
                msg,
            );
        }
    }
}
