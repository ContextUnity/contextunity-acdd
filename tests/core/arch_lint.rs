use crate::common::Workspace;
use acdd_core::config::load_adapter;
use acdd_core::lint::{LintCategory, LintSeverity};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::{
    analyze::{analyze_with_mode, AnalyzeMode, AnalyzeRequest},
    lint::{enforced_invariant_ids, run_lint_with_diff, syntax_paged, LintRequest},
    reader,
    traversal::{duplicates_paged, query_with_path_options, GraphQueryOptions, ImpactDirection},
};
use acdd_index::docs;
use acdd_index::models::details::NodeDetailKey;
use acdd_index::pipeline;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[path = "arch_lint/complexity_and_rules.rs"]
mod complexity_and_rules;
#[path = "arch_lint/dead_tails_and_soundness.rs"]
mod dead_tails_and_soundness;
#[path = "arch_lint/primitives_and_hygiene.rs"]
mod primitives_and_hygiene;
#[path = "arch_lint/registry_and_examples.rs"]
mod registry_and_examples;
#[path = "arch_lint/selectors_and_ast_patterns.rs"]
mod selectors_and_ast_patterns;

/// Ids of the repository rules of `arch`: restricts an eval to them, leaving out the embedded built-in examples.
fn repository_rule_ids(arch: &acdd_core::lint::ArchitectureConfig) -> Vec<String> {
    arch.rules.iter().map(|rule| rule.id.clone()).collect()
}

fn page(limit: usize, offset: usize, generation: Option<&str>) -> QueryOptions {
    QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(limit),
        offset,
        None,
        generation.map(str::to_owned),
    )
    .unwrap()
}

/// Evaluates the examples of the rules `ids` declared in `yaml` without a code map.
#[cfg(feature = "lang-python")]
fn eval_declared(yaml: &str, ids: &[&str]) -> Value {
    let arch =
        acdd_core::config::lint_file::architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&ids),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap()
}
