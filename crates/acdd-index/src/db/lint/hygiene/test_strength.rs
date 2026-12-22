//! Test-strength rule over persisted `test_facts` and indexed test-to-helper call edges.

use super::integrity_rules::{helper_facts, is_test_helper, report};
use crate::ast::visitor::integrity_facts::TestFacts;
use crate::db::lint::types::{IndexedNode, LintIndexData, LintViolation};
use crate::languages::by_id;
use acdd_core::contracts::facts::{EdgeKind, TestRole};
use acdd_lint::BuiltinRuleId;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

fn has_test_facts(language: &str) -> bool {
    by_id(language)
        .and_then(|p| p.syntax_grammar_spec())
        .and_then(|s| s.test_facts)
        .is_some()
}

/// Reports test cases with no assertions, presence-only assertions (after transitive helper credit),
/// or wall-clock sleeps (directly or in a reached test helper, reported once at the sleep line).
pub(in crate::db::lint) fn collect_test_strength_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    let (Some(nodes), Some(edges)) = (&index.nodes, &index.edges) else {
        return Ok(());
    };
    let is_test_node = |n: &IndexedNode| !n.generated && (n.is_test || index.is_file_test(&n.path));
    let test_ids: Vec<&str> = nodes
        .values()
        .filter(|n| is_test_node(n))
        .map(|n| n.id.as_str())
        .collect();
    if test_ids.is_empty() {
        return Ok(());
    }
    let facts_by_id = helper_facts(conn, &test_ids)?;
    let mut helper_calls: HashMap<i64, Vec<i64>> = HashMap::new();
    for edge in edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.is_confident())
    {
        let (Some(src), Some(dst)) = (nodes.get(&edge.src_hash), nodes.get(&edge.dst_hash)) else {
            continue;
        };
        if is_test_node(src) && is_test_helper(dst, index) {
            helper_calls.entry(src.hash).or_default().push(dst.hash);
        }
    }
    let mut reported_sleeps: HashSet<(String, usize)> = HashSet::new();
    let rule = BuiltinRuleId::SyntaxTestStrength;
    let tests = nodes.values().filter(|n| {
        !n.generated
            && n.is_test
            && n.test_role == Some(TestRole::TestCase)
            && index.scope.in_scope(&n.path)
    });
    for test in tests {
        if !has_test_facts(&test.language) {
            continue;
        }
        let mut credited = facts_by_id.get(&test.id).cloned().unwrap_or_default();
        report_sleeps(test, &credited, &mut reported_sleeps, violations);
        for helper in reached_helpers(test.hash, &helper_calls, nodes) {
            if let Some(facts) = facts_by_id.get(&helper.id) {
                credited.credit(facts);
                report_sleeps(helper, facts, &mut reported_sleeps, violations);
            }
        }
        let id = (test.path.clone(), test.qualname.clone());
        let value_assertions = credited.strict + credited.other;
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
    Ok(())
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
