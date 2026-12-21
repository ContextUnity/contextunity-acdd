//! Diff-scoped integrity rules: test weakening and suppression growth, compared per scope with the baseline revision.

use super::baseline_source::BaselineSource;
use super::revision_scopes::Revisions;
use crate::ast::visitor::integrity_facts::TestFacts;
use crate::db::lint::syntax::Identity;
use crate::db::lint::types::{IndexedNode, LintIndexData, LintViolation};
use acdd_core::contracts::facts::{EdgeKind, TestRole};
use acdd_lint::BuiltinRuleId;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

/// Most changed production symbols a finding names.
const MAX_NAMED_SYMBOLS: usize = 5;

/// A test's callees: each indexed node with the facts of the test helper it is, `None` for any other callee.
type Callees<'i> = Vec<(&'i IndexedNode, Option<TestFacts>)>;

/// Reports the `enabled` diff-scoped integrity rules for `paths`, extracting both revisions of the changed files once.
pub(in crate::db::lint) fn collect_integrity_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    paths: &[&str],
    ((baseline, current), enabled): (
        (
            &BaselineSource<'_>,
            impl Fn(&str) -> Result<Option<String>, ()>,
        ),
        &[BuiltinRuleId],
    ),
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let Some(revs) = Revisions::load(baseline, paths, current) else {
        return Ok(());
    };
    if enabled.contains(&BuiltinRuleId::SyntaxWeakenedAssertion) {
        test_weakening(conn, index, (&revs, baseline.label()), violations)?;
    }
    if enabled.contains(&BuiltinRuleId::SyntaxSuppressionGrowth) {
        suppression_growth(&revs, baseline.label(), violations);
    }
    Ok(())
}

/// Test scopes whose assertions weakened against the baseline revision while the diff changes production
/// callables: fewer strict or total assertions, a changed expected literal, or an added skip marker. Assertions a test
/// gained through helpers it newly calls count as its own; a removed test counts as fully weakened.
fn test_weakening(
    conn: &Connection,
    index: &mut LintIndexData,
    (revs, label): (&Revisions, &str),
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let production = revs.changed_production();
    if production.is_empty() {
        return Ok(());
    }
    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    let calls = test_callees(conn, index, revs)?;
    let mut weakened =
        |(id, line): (&Identity, usize), reasons: &[String], reached: Vec<&Identity>| {
            let named = if reached.is_empty() {
                production.iter().copied().collect::<Vec<_>>()
            } else {
                reached
            };
            let named: Vec<&str> = (named.into_iter().take(MAX_NAMED_SYMBOLS))
                .map(|id| id.1.as_str())
                .collect();
            let message = format!(
                "test '{}' weakened vs {} ({}) while the diff changes production: {}",
                id.1,
                label,
                reasons.join(", "),
                named.join(", ")
            );
            let rule = BuiltinRuleId::SyntaxWeakenedAssertion;
            report(violations, rule, (id, line), message);
        };
    for (id, scope) in revs.current.iter().filter(|(_, s)| s.is_test) {
        let Some(base) = revs.origin(id) else {
            continue;
        };
        let (mut now, mut reached) = (scope.tests.clone(), Vec::new());
        for (callee, helper) in calls.get(id).into_iter().flatten() {
            match helper {
                Some(facts) if !base.callees.contains(&callee.name) => now.credit(facts),
                Some(_) => {}
                None => {
                    reached.extend(production.get(&(callee.path.clone(), callee.qualname.clone())))
                }
            }
        }
        let reasons = weakening(&base.tests, &now);
        if !reasons.is_empty() {
            weakened((id, scope.line), &reasons, reached);
        }
    }
    let moved_from: HashSet<&Identity> = revs.moved.values().collect();
    let deleted_prod_ids: Vec<(&Identity, &super::revision_scopes::RevisionScope)> = revs
        .baseline
        .iter()
        .filter(|(id, s)| {
            !s.is_test && s.callable && !revs.current.contains_key(*id) && !moved_from.contains(id)
        })
        .collect();
    let deleted_prod_files: HashSet<&str> = deleted_prod_ids
        .iter()
        .filter(|((path, _), _)| !revs.current.keys().any(|(cp, _)| cp == path))
        .map(|((path, _), _)| path.as_str())
        .collect();
    let deleted_prod: HashSet<&str> = deleted_prod_ids
        .iter()
        .map(|(_, s)| s.name.as_str())
        .collect();
    let deleted_prod_qual: HashSet<&str> = deleted_prod_ids
        .iter()
        .map(|((_, q), _)| q.as_str())
        .collect();
    let surviving_changed_prod_ids: Vec<(&Identity, &super::revision_scopes::RevisionScope)> =
        production
            .iter()
            .filter_map(|id| {
                let curr = revs.current.get(*id)?;
                // Visibility narrowing alone (e.g. `pub` -> `pub(crate)`) after deleting a module's
                // sole external caller is not a behavioral change to surviving production.
                if let Some(prev) = revs.origin(id) {
                    if prev.body == curr.body
                        && prev.params == curr.params
                        && prev.is_public
                        && !curr.is_public
                        && !deleted_prod_ids.is_empty()
                    {
                        return None;
                    }
                }
                Some((*id, curr))
            })
            .collect();
    let surviving_changed_prod: HashSet<&str> = surviving_changed_prod_ids
        .iter()
        .map(|(_, s)| s.name.as_str())
        .collect();
    let surviving_changed_qual: HashSet<&str> = surviving_changed_prod_ids
        .iter()
        .map(|((_, q), _)| q.as_str())
        .collect();
    let removed = revs.baseline.iter().filter(|(id, s)| {
        let gone = !revs.current.contains_key(*id) && !moved_from.contains(id);
        let in_deleted_unit = is_deleted_companion_test(&id.0, &deleted_prod_files, revs);
        s.is_test
            && !s.tests.is_empty()
            && gone
            && !in_deleted_unit
            && !only_calls_deleted_production(
                s,
                (&deleted_prod, &deleted_prod_qual),
                (&surviving_changed_prod, &surviving_changed_qual),
            )
    });
    for (id, base) in removed {
        weakened((id, base.line), &["test removed".to_owned()], Vec::new());
    }
    Ok(())
}

/// True when a removed test lives in a deleted file colocated with a completely deleted production module
/// (e.g. `foo/tests.rs` alongside deleted `foo.rs` or `foo/mod.rs`).
fn is_deleted_companion_test(
    test_path: &str,
    deleted_prod_files: &HashSet<&str>,
    revs: &Revisions,
) -> bool {
    if revs.current.keys().any(|(cp, _)| cp == test_path) {
        return false;
    }
    let Some((dir, _)) = test_path.rsplit_once('/') else {
        return false;
    };
    let rs_sibling = format!("{dir}.rs");
    let mod_sibling = format!("{dir}/mod.rs");
    let py_init = format!("{dir}/__init__.py");
    deleted_prod_files.contains(rs_sibling.as_str())
        || deleted_prod_files.contains(mod_sibling.as_str())
        || deleted_prod_files.contains(py_init.as_str())
}

/// True when a removed test called deleted baseline production callables and no surviving changed one.
fn only_calls_deleted_production(
    base: &super::revision_scopes::RevisionScope,
    (deleted_prod, deleted_qual): (&HashSet<&str>, &HashSet<&str>),
    (surviving_changed_prod, surviving_changed_qual): (&HashSet<&str>, &HashSet<&str>),
) -> bool {
    if deleted_prod.is_empty() || base.callees.is_empty() {
        return false;
    }
    let matches_qual = |callee: &str, quals: &HashSet<&str>| {
        let norm = callee.replace("::", ".");
        norm.contains('.')
            && quals
                .iter()
                .any(|q| q == &norm || q.ends_with(&format!(".{norm}")))
    };
    let mut called_deleted = false;
    for callee in &base.callees {
        if callee.contains('.') || callee.contains("::") {
            if matches_qual(callee, surviving_changed_qual) {
                return false;
            }
            if matches_qual(callee, deleted_qual) {
                called_deleted = true;
            }
            continue;
        }
        if surviving_changed_prod.contains(callee.as_str()) {
            return false;
        }
        if deleted_prod.contains(callee.as_str()) {
            called_deleted = true;
        }
    }
    called_deleted
}

/// Suppressions the diff adds without a stated reason, per scope against the baseline revision; a moved scope keeps
/// the suppressions it had.
fn suppression_growth(revs: &Revisions, label: &str, violations: &mut Vec<LintViolation>) {
    for (id, scope) in &revs.current {
        let base = revs.origin(id).into_iter().flat_map(|b| &b.suppressions);
        let mut had: Vec<_> = base.map(|s| (&s.marker, s.reason)).collect();
        for added in scope.suppressions.iter().filter(|s| !s.reason) {
            if let Some(at) = had.iter().position(|h| *h == (&added.marker, false)) {
                had.swap_remove(at);
                continue;
            }
            let message = format!(
                "suppression '{}' added without a stated reason vs {}",
                added.marker, label
            );
            let rule = BuiltinRuleId::SyntaxSuppressionGrowth;
            report(violations, rule, (id, added.line), message);
        }
    }
}

/// Reports `message` for scope `id` under `rule`; the registry applies the rule's resolved severity and invariant.
pub(super) fn report(
    violations: &mut Vec<LintViolation>,
    rule: BuiltinRuleId,
    ((path, symbol), line): (&Identity, usize),
    message: String,
) {
    let decl = rule.decl();
    violations.push(LintViolation {
        category: decl.category,
        rule_id: LintViolation::static_rule_id(rule.as_str()),
        path: path.clone(),
        line: Some(line),
        message,
        symbol: Some(symbol.clone()),
        suggestion: Some(decl.fix.to_owned()),
        fix: Some(decl.fix.to_owned()),
        ..Default::default()
    });
}

/// What a test's facts lost against its baseline.
fn weakening(base: &TestFacts, now: &TestFacts) -> Vec<String> {
    let mut reasons = Vec::new();
    let (base_all, now_all) = (
        base.strict + base.other + base.presence,
        now.strict + now.other + now.presence,
    );
    for (what, was, is) in [
        ("strict assertions", base.strict, now.strict),
        ("assertions", base_all, now_all),
    ] {
        if is < was {
            reasons.push(format!("{what} {was} -> {is}"));
        }
    }
    if now.skips > base.skips {
        reasons.push(format!("skip markers {} -> {}", base.skips, now.skips));
    }
    let lost = unmatched(&base.literals, &now.literals);
    let gained = unmatched(&now.literals, &base.literals);
    if let (Some(old), Some(new)) = (lost.first(), gained.first()) {
        reasons.push(format!("expected literal {old:?} -> {new:?}"));
    }
    reasons
}

/// Entries of `from` left after removing one match in `other` per entry of `other`.
fn unmatched<'a>(from: &'a [String], other: &[String]) -> Vec<&'a String> {
    let mut left: Vec<&String> = other.iter().collect();
    let mut rest = Vec::new();
    for item in from {
        match left.iter().position(|l| *l == item) {
            Some(at) => drop(left.swap_remove(at)),
            None => rest.push(item),
        }
    }
    rest
}

/// The callees of every current test scope from indexed call edges, with the test facts of the helpers among them.
fn test_callees<'i>(
    conn: &Connection,
    index: &'i LintIndexData,
    revs: &Revisions,
) -> Result<HashMap<Identity, Callees<'i>>> {
    let (Some(nodes), Some(by_path), Some(edges)) =
        (&index.nodes, &index.nodes_by_path, &index.edges)
    else {
        return Ok(HashMap::new());
    };
    let mut tests: HashMap<i64, &Identity> = HashMap::new();
    for id in (revs.current.iter()).filter_map(|(id, s)| s.is_test.then_some(id)) {
        let hashes = by_path.get(&id.0).into_iter().flatten();
        let node = hashes
            .filter_map(|h| nodes.get(h))
            .find(|n| n.qualname == id.1);
        tests.extend(node.map(|n| (n.hash, id)));
    }
    let calls = (edges.iter()).filter(|e| e.kind == EdgeKind::Calls && e.is_confident());
    let pairs: Vec<(&Identity, &IndexedNode)> = calls
        .filter_map(|e| Some((*tests.get(&e.src_hash)?, nodes.get(&e.dst_hash)?)))
        .collect();
    let helper_ids: Vec<&str> = (pairs.iter())
        .filter(|(_, n)| is_test_helper(n, index))
        .map(|(_, n)| n.id.as_str())
        .collect();
    let facts = helper_facts(conn, &helper_ids)?;
    let mut by_test: HashMap<Identity, Callees<'i>> = HashMap::new();
    for (test, callee) in pairs {
        let helper = is_test_helper(callee, index)
            .then(|| facts.get(&callee.id).cloned().unwrap_or_default());
        let callees = by_test.entry(test.clone()).or_default();
        callees.push((callee, helper));
    }
    Ok(by_test)
}

/// Whether `node` is a test helper (test-scoped or test-file callable that is not itself a test case).
pub(super) fn is_test_helper(node: &IndexedNode, index: &LintIndexData) -> bool {
    (node.is_test || index.is_file_test(&node.path)) && node.test_role != Some(TestRole::TestCase)
}

/// The test facts of the indexed nodes `ids`, read once.
pub(super) fn helper_facts(conn: &Connection, ids: &[&str]) -> Result<HashMap<String, TestFacts>> {
    let mut stmt = conn.prepare(
        "SELECT n.id, json_extract(n.details, '$.test_facts') FROM nodes n
         WHERE n.id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = stmt.query([serde_json::to_string(ids)?])?;
    let mut facts = HashMap::new();
    while let Some(row) = rows.next()? {
        let raw: Option<String> = row.get(1)?;
        let parsed = raw.and_then(|raw| serde_json::from_str(&raw).ok());
        facts.extend(parsed.map(|parsed| (row.get::<_, String>(0).unwrap_or_default(), parsed)));
    }
    Ok(facts)
}
