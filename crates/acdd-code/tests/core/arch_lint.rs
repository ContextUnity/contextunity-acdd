use crate::common::Workspace;
use acdd_code::docs;
use acdd_code::lint_contract::{LintCategory, LintSeverity};
use acdd_code::models::details::NodeDetailKey;
use acdd_code::pipeline;
use acdd_code::{
    spectrum::{
        analyze::{analyze_with_mode, AnalyzeMode, AnalyzeRequest},
        lint::{enforced_invariant_ids, syntax_paged},
        traversal::{
            duplicates_paged, query_with_path_options, GraphQueryOptions, ImpactDirection,
        },
    },
    store::reader,
};
use acdd_core::response::{QueryOptions, ResponsePolicy};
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
fn repository_rule_ids(arch: &acdd_code::lint_contract::ArchitectureConfig) -> Vec<String> {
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
        acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[("t.yaml", yaml)])
            .unwrap();
    let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    acdd_code::spectrum::lint::eval_rules(&acdd_code::spectrum::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&ids),
        link_fn: acdd_code::linker::link_compact_with_typed_registry,
    })
    .unwrap()
}
