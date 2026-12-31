//! Architecture rule evaluation: the per-run entry point dispatching each rule kind to its evaluator.

mod contracts;
mod cycles;
mod edges;
pub(crate) mod membership;
mod perf_io;
mod predicates;
mod type_contract;

pub(crate) use perf_io::collect_perf_io_violations;
pub(crate) use predicates::{
    check_dependency_edge_violation, check_external_rule_violation,
    check_single_owner_edge_violation, external_source_matches_selector,
};

use super::ast_pattern::eval_ast_patterns_batched;
use super::catalog::rules::LoadedRule;
use super::docs_lint::{evaluate_doc_integrity_rule, DocIntegrityFinding};
use super::types::{ArchSourceProvider, LintIndexData, LintViolation};
use crate::lint_contract::{ArchRuleKind, ArchitectureConfig, ZoneSelector};
use crate::models::tags::EdgeKind;
use crate::store::lattice::LintLattice;
use crate::store::source::VerifiedSourceCache;
use anyhow::Result;
use contracts::{eval_boundary_entry, eval_must_implement};
use cycles::eval_forbid_cycles;
use edges::{
    eval_dependency_rule, eval_single_owner, eval_table_single_writer, ArchGraph, InLoopIndex,
};
use rayon::prelude::*;
use std::collections::HashSet;
use type_contract::eval_type_contract;

pub(crate) fn evaluate_arch_rules(
    conn: &dyn LintLattice,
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
                | ArchRuleKind::TableSingleWriter
                | ArchRuleKind::ForbidCycles
                | ArchRuleKind::BoundaryEntry
                | ArchRuleKind::MustImplement
        )
    });
    let needs_in_loop = rules.iter().any(|r| r.spec.in_loop.is_some());
    let needs_external = rules.iter().any(|r| {
        let to_ext = !r.spec.forbid_external_symbols.is_empty()
            || (r.spec.to.as_ref()).is_some_and(|s| !s.external_symbols.is_empty());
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
            ArchRuleKind::DocIntegrity | ArchRuleKind::AstPattern | ArchRuleKind::TypeContract
        ) && r
            .spec
            .from
            .as_ref()
            .is_some_and(ZoneSelector::has_node_scope)
    });
    if needs_graph || needs_scoped_nodes || needs_in_loop {
        index.ensure_nodes(conn)?;
    }
    if needs_graph {
        index.ensure_edges(conn)?;
    }
    if needs_external {
        index.ensure_external(conn)?;
    }
    let needs_runtime_imports = rules.iter().any(|r| {
        r.spec.kind == ArchRuleKind::ForbidCycles
            && r.spec.confidences.is_empty()
            && (r.spec.edge_kinds.is_empty() || r.spec.edge_kinds.contains(&EdgeKind::Imports))
    });
    let in_loop = if needs_in_loop {
        index.ensure_call_occurrences(conn)?;
        Some(InLoopIndex::load(index))
    } else {
        None
    };
    let runtime_imports = if needs_runtime_imports {
        Some(crate::spectrum::traversal::cycles::runtime_import_edges(
            conn,
        )?)
    } else {
        None
    };
    let graph = needs_graph.then(|| ArchGraph::build(index, in_loop, runtime_imports));

    let mut source_cache = VerifiedSourceCache::new();
    let mut ast_rules: Vec<&LoadedRule> = Vec::new();
    for &loaded in rules {
        match loaded.spec.kind {
            ArchRuleKind::DocIntegrity => evaluate_doc_integrity_rule(
                index,
                loaded,
                &arch.zones,
                doc_findings,
                violations,
                &mut doc_integrity_covered,
            ),
            ArchRuleKind::AstPattern => ast_rules.push(loaded),
            ArchRuleKind::TypeContract => eval_type_contract(index, arch, loaded, violations),
            _ => {}
        }
    }
    if let Some(graph) = &graph {
        // Graph rules only read the loaded index; results concatenate in rule order.
        let per_rule: Vec<Vec<LintViolation>> = rules
            .par_iter()
            .map(|&loaded| eval_graph_rule(index, arch, graph, loaded))
            .collect();
        violations.extend(per_rule.into_iter().flatten());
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

fn eval_graph_rule(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
) -> Vec<LintViolation> {
    let mut found = Vec::new();
    let out = &mut found;
    match loaded.spec.kind {
        ArchRuleKind::ForbidDependency => {
            eval_dependency_rule(index, arch, graph, loaded, false, out)
        }
        ArchRuleKind::AllowOnlyDependencies => {
            eval_dependency_rule(index, arch, graph, loaded, true, out)
        }
        ArchRuleKind::SingleOwner => eval_single_owner(index, arch, graph, loaded, out),
        ArchRuleKind::TableSingleWriter => {
            eval_table_single_writer(index, arch, graph, loaded, out)
        }
        ArchRuleKind::ForbidCycles => eval_forbid_cycles(index, arch, graph, loaded, out),
        ArchRuleKind::BoundaryEntry => eval_boundary_entry(index, arch, graph, loaded, out),
        ArchRuleKind::MustImplement => eval_must_implement(index, arch, loaded, out),
        ArchRuleKind::TypeContract
        | ArchRuleKind::DocIntegrity
        | ArchRuleKind::AstPattern
        | ArchRuleKind::Builtin => {}
    }
    found
}
