//! Architecture rule evaluation: the per-run entry point dispatching each rule kind to its evaluator.

mod contracts;
mod cycles;
mod edges;
mod predicates;

pub(in crate::db::lint) use predicates::{
    check_dependency_edge_violation, check_external_rule_violation,
    check_single_owner_edge_violation, external_source_matches_selector,
};

use super::ast_pattern::eval_ast_patterns_batched;
use super::catalog::rules::LoadedRule;
use super::docs_lint::{evaluate_doc_integrity_rule, DocIntegrityFinding};
use super::types::{ArchSourceProvider, LintIndexData, LintViolation};
use crate::db::source::VerifiedSourceCache;
use acdd_lint::{ArchRuleKind, ArchitectureConfig, ZoneSelector};
use anyhow::Result;
use contracts::{eval_boundary_entry, eval_must_implement};
use cycles::eval_forbid_cycles;
use edges::{eval_dependency_rule, eval_single_owner, InterfaceDispatchIndex};
use rusqlite::Connection;
use std::collections::HashSet;

pub(super) fn evaluate_arch_rules(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    rules: &[&LoadedRule],
    doc_findings: &[DocIntegrityFinding],
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<HashSet<(String, usize, String)>> {
    let mut doc_integrity_covered = HashSet::new();
    if rules.is_empty() {
        return Ok(doc_integrity_covered);
    }
    let needs_graph = rules.iter().any(|r| {
        matches!(
            r.spec.kind,
            ArchRuleKind::ForbidDependency
                | ArchRuleKind::AllowOnlyDependencies
                | ArchRuleKind::SingleOwner
                | ArchRuleKind::ForbidCycles
                | ArchRuleKind::BoundaryEntry
                | ArchRuleKind::MustImplement
        )
    });
    let needs_external = rules.iter().any(|r| {
        let to_ext = r
            .spec
            .to
            .as_ref()
            .is_some_and(|s| !s.external_symbols.is_empty());
        to_ext
            && matches!(
                r.spec.kind,
                ArchRuleKind::ForbidDependency
                    | ArchRuleKind::SingleOwner
                    | ArchRuleKind::AllowOnlyDependencies
            )
    });

    let needs_scoped_nodes = rules.iter().any(|r| {
        matches!(
            r.spec.kind,
            ArchRuleKind::DocIntegrity | ArchRuleKind::AstPattern
        ) && r
            .spec
            .from
            .as_ref()
            .is_some_and(ZoneSelector::has_node_scope)
    });
    if needs_graph || needs_scoped_nodes {
        index.ensure_nodes(conn)?;
    }
    if needs_graph {
        index.ensure_edges(conn)?;
    }
    if needs_external {
        index.ensure_external(conn)?;
    }
    let dispatch_idx = needs_graph.then(|| InterfaceDispatchIndex::build(index));

    let mut source_cache = VerifiedSourceCache::new();
    let mut ast_rules: Vec<&LoadedRule> = Vec::new();
    for &loaded in rules {
        let spec = &loaded.spec;
        match spec.kind {
            ArchRuleKind::ForbidDependency => eval_dependency_rule(
                index,
                arch,
                dispatch_idx.as_ref().expect("dispatch_idx built"),
                loaded,
                false,
                violations,
            ),
            ArchRuleKind::AllowOnlyDependencies => eval_dependency_rule(
                index,
                arch,
                dispatch_idx.as_ref().expect("dispatch_idx built"),
                loaded,
                true,
                violations,
            ),
            ArchRuleKind::SingleOwner => eval_single_owner(index, arch, loaded, violations),
            ArchRuleKind::ForbidCycles => eval_forbid_cycles(index, arch, loaded, violations),
            ArchRuleKind::BoundaryEntry => eval_boundary_entry(
                index,
                arch,
                dispatch_idx.as_ref().expect("dispatch_idx built"),
                loaded,
                violations,
            ),
            ArchRuleKind::MustImplement => eval_must_implement(index, arch, loaded, violations),
            ArchRuleKind::DocIntegrity => evaluate_doc_integrity_rule(
                index,
                loaded,
                &arch.zones,
                doc_findings,
                violations,
                &mut doc_integrity_covered,
            ),
            ArchRuleKind::AstPattern => ast_rules.push(loaded),
            ArchRuleKind::Builtin => {}
        }
    }
    eval_ast_patterns_batched(
        conn,
        index,
        arch,
        &ast_rules,
        sources,
        &mut source_cache,
        violations,
    )?;
    Ok(doc_integrity_covered)
}
