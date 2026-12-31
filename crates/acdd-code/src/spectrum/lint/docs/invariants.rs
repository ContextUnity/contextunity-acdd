//! Duplicate/orphan invariant checks, test reach, and doc lint evaluation entry points.

use super::claims::{
    collect_broken_doc_links, collect_doc_claims_and_errors, DeclaredInvariantRef,
    DocIntegrityFinding,
};
use crate::lint_contract::{BuiltinRuleId, LintCategory, LintSeverity};
use crate::models::stable_hash64;
use crate::spectrum::lint::catalog::membership::SelectorPaths;
use crate::spectrum::lint::catalog::rules::LoadedRule;
use crate::spectrum::lint::types::{LintIndexData, LintViolation};
use crate::store::lattice::LintLattice;
use crate::store::paging;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

fn check_duplicate_and_orphan_invariants(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    enforced_invariants: &BTreeSet<String>,
    declared_invariants: &[DeclaredInvariantRef],
    non_contract_by_id: &BTreeMap<String, Vec<DeclaredInvariantRef>>,
    findings: &mut Vec<DocIntegrityFinding>,
) -> Result<()> {
    let scope = Some(&index.scope);
    for (inv_id, refs) in non_contract_by_id {
        if refs.len() <= 1 {
            continue;
        }
        let first = &refs[0];
        for dup in refs {
            if scope.is_some_and(|s| !s.in_scope(&dup.doc_path)) {
                continue;
            }
            let mut f = DocIntegrityFinding::new(
                "duplicate_invariant",
                BuiltinRuleId::DocsDuplicateInvariant,
                LintSeverity::Error,
                dup.doc_path.clone(),
                dup.line,
                format!(
                    "duplicate non-contract invariant '{inv_id}' (declared {} times; first at {}:{})",
                    refs.len(),
                    first.doc_path,
                    first.line
                ),
            );
            f.invariant = Some(inv_id.clone());
            findings.push(f);
        }
    }

    if declared_invariants.is_empty() {
        return Ok(());
    }
    let mut governed_targets: HashMap<i64, Vec<i64>> = HashMap::new();
    for (src, dst) in crate::store::lattice::LintLattice::lint_governed_invariant_edges(conn)? {
        governed_targets.entry(src).or_default().push(dst);
    }
    let mut test_reachable: Option<HashSet<i64>> = None;
    for inv in declared_invariants {
        if scope.is_some_and(|s| !s.in_scope(&inv.doc_path)) {
            continue;
        }
        let node_hash = stable_hash64(inv.node_id.as_str());
        let Some(targets) = governed_targets.get(&node_hash) else {
            if !enforced_invariants.contains(&inv.id) {
                let mut f = DocIntegrityFinding::new(
                    "orphan_invariant",
                    BuiltinRuleId::DocsOrphanInvariant,
                    LintSeverity::Warn,
                    inv.doc_path.clone(),
                    inv.line,
                    format!(
                        "orphan invariant '{}' has no verified governs symbol link or acdd-rule",
                        inv.id
                    ),
                );
                f.invariant = Some(inv.id.clone());
                findings.push(f);
            }
            continue;
        };
        if enforced_invariants.contains(&inv.id) {
            continue;
        }
        if let Some(f) = check_invariant_test_reach(conn, index, inv, targets, &mut test_reachable)?
        {
            findings.push(f);
        }
    }
    Ok(())
}

fn check_invariant_test_reach(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    inv: &DeclaredInvariantRef,
    targets: &[i64],
    cache: &mut Option<HashSet<i64>>,
) -> Result<Option<DocIntegrityFinding>> {
    let reachable = match cache {
        Some(set) => set,
        None => cache.insert(index.liveness(conn)?.test_reachable_hashes()),
    };
    if targets.iter().any(|h| reachable.contains(h)) {
        return Ok(None);
    }
    let mut f = DocIntegrityFinding::new(
        "invariant_without_test_reach",
        BuiltinRuleId::DocsInvariantWithoutTestReach,
        LintSeverity::Warn,
        inv.doc_path.clone(),
        inv.line,
        format!(
            "invariant '{}' governs symbol(s) unreachable from any test",
            inv.id
        ),
    );
    f.invariant = Some(inv.id.clone());
    Ok(Some(f))
}

fn collect_doc_findings(
    conn: &dyn LintLattice,
    single_doc_path: Option<&str>,
    index: Option<&LintIndexData>,
    enforced_invariants: &BTreeSet<String>,
    generation: Option<&str>,
) -> Result<Vec<DocIntegrityFinding>> {
    let scope = index.map(|i| &i.scope);
    let mut findings = Vec::new();
    let is_lint_mode = single_doc_path.is_none();
    conn.with_budget(
        acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        &mut |budget| {
            budget()?;
            let (declared_invariants, non_contract_by_id) = collect_doc_claims_and_errors(
                conn,
                single_doc_path,
                scope,
                index.and_then(LintIndexData::workspace_root),
                is_lint_mode,
                generation,
                &mut findings,
            )?;

            if is_lint_mode {
                if let Some(index) = index {
                    check_duplicate_and_orphan_invariants(
                        conn,
                        index,
                        enforced_invariants,
                        &declared_invariants,
                        &non_contract_by_id,
                        &mut findings,
                    )?;
                }
            }
            Ok(())
        },
    )?;

    Ok(findings)
}

pub(crate) fn collect_scoped_doc_findings(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    enforced_invariants: &BTreeSet<String>,
) -> Result<Vec<DocIntegrityFinding>> {
    collect_doc_findings(conn, None, Some(index), enforced_invariants, None)
}

fn push_finding_violation(
    violations: &mut Vec<LintViolation>,
    f: &DocIntegrityFinding,
    category: LintCategory,
    rule_id: acdd_core::contracts::ids::RuleId,
    severity: LintSeverity,
    rule: Option<&LoadedRule>,
) {
    let message = match rule.and_then(|r| r.spec.message.as_deref()) {
        Some(prefix) if !prefix.trim().is_empty() => format!("{prefix}: {}", f.message),
        _ => f.message.clone(),
    };
    violations.push(LintViolation {
        category,
        rule_id,
        severity,
        path: f.path.clone(),
        line: Some(f.line),
        column: None,
        message,
        invariant: f
            .invariant
            .clone()
            .or_else(|| rule.and_then(|r| r.spec.invariant().map(str::to_owned))),
        rule_source: rule.and_then(|r| r.source.clone()),
        symbol: f.symbol.clone(),
        target: f.target.clone(),
        suggestion: None,
        fix: rule.and_then(|r| r.spec.fix.clone()),
        escalated: false,
        ..Default::default()
    });
}

pub(crate) fn evaluate_doc_integrity_rule(
    index: &LintIndexData,
    rule: &LoadedRule,
    zones: &BTreeMap<String, Vec<String>>,
    findings: &[DocIntegrityFinding],
    violations: &mut Vec<LintViolation>,
    covered: &mut HashSet<(String, usize, String)>,
) {
    let from_sel = rule
        .spec
        .from
        .as_ref()
        .map(|s| SelectorPaths::new(s, zones));
    for f in findings {
        if f.kind == "invariant_without_test_reach" {
            continue;
        }
        if let Some(from_sel) = &from_sel {
            let lang = index.file_language(&f.path);
            let matched = if from_sel.selector.has_node_scope() {
                index.any_file_node(&f.path, |n| from_sel.matches_node(n, lang))
            } else {
                from_sel.matches_file(&f.path, lang)
            };
            if !matched {
                continue;
            }
        }
        let severity = match f.kind {
            "orphan_invariant" | "stale_doc_sections" => rule.spec.severity(),
            _ => f.default_severity.max(rule.spec.severity()),
        };
        covered.insert((f.path.clone(), f.line, f.kind.to_owned()));
        push_finding_violation(
            violations,
            f,
            LintCategory::Arch,
            rule.rule_id.clone(),
            severity,
            Some(rule),
        );
    }
}

pub(crate) fn evaluate_docs_lint(
    findings: &[DocIntegrityFinding],
    doc_integrity_covered: &HashSet<(String, usize, String)>,
    violations: &mut Vec<LintViolation>,
) {
    for f in findings {
        if !doc_integrity_covered.contains(&(f.path.clone(), f.line, f.kind.to_owned())) {
            push_finding_violation(
                violations,
                f,
                LintCategory::Docs,
                LintViolation::static_rule_id(f.rule_id.as_str()),
                f.default_severity,
                None,
            );
        }
    }
}

/// Canonical `doc_diagnostics` projection shared with `reader::diagnostics::analyze_summary_paged`.
pub(crate) fn document_diagnostics_paged(
    conn: &dyn LintLattice,
    path: &str,
    options: &QueryOptions,
    generation: &str,
) -> Result<Value> {
    const MAX_DOCUMENT_DIAGNOSTICS: usize = 2000;
    let empty_enforced = BTreeSet::new();
    let findings = collect_doc_findings(conn, Some(path), None, &empty_enforced, Some(generation))?;
    let mut diagnostics: Vec<Value> = collect_broken_doc_links(conn, path)?;
    diagnostics.extend(findings.into_iter().filter_map(|f| f.raw_diagnostic));
    diagnostics.sort_by(|left, right| {
        left["line"]
            .as_u64()
            .cmp(&right["line"].as_u64())
            .then_with(|| left["kind"].as_str().cmp(&right["kind"].as_str()))
            .then_with(|| left.to_string().cmp(&right.to_string()))
    });
    diagnostics.truncate(MAX_DOCUMENT_DIAGNOSTICS);
    let total = diagnostics.len();
    let items = diagnostics
        .into_iter()
        .skip(options.offset)
        .take(options.limit)
        .collect();
    Ok(paging::value(items, total, options, generation))
}
