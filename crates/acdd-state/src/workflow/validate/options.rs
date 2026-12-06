//! Public options and resolved invocation types for workflow validation.

use crate::workflow::schema::TestFilterConfig;
use acdd_core::config::SpecConfig;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::subsystems::SubsystemRegistry;
use std::collections::BTreeMap;

/// Options controlling fail-closed `validate_workflow` execution.
#[derive(Default)]
pub struct WorkflowValidationOptions<'a> {
    /// Registered host and external `DomainProvider`s (`None` validates against zero providers).
    pub domain_providers: Option<&'a CompositeDomainProvider>,
    /// Workspace `acdd.yaml` `modules:` override combined with `profile.modules`.
    pub acdd_modules: Option<&'a SubsystemRegistry>,
    /// Effective `acdd.yaml` `specs:` collection registry (`None` defaults to built-in `milestones`/`plans`).
    pub spec_collections: Option<&'a BTreeMap<String, SpecConfig>>,
    /// When `true`, any gate referencing an `unbound: true` command fails with `CommandUnbound`.
    pub require_bound_commands: bool,
}

/// Selected command invocation after resolving `Pattern` specificity and YAML order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCommandInvocation {
    /// Command template string (still before `{test_filter}` expansion).
    pub command: String,
    /// Optional `--test` filter configuration.
    pub test_filter: Option<TestFilterConfig>,
    /// Optional timeout override in seconds.
    pub timeout_seconds: Option<u64>,
    /// Path-pattern to `{scope_target}` argument overrides.
    pub scope_args_by_pattern: BTreeMap<String, String>,
    /// Sorted `scope` paths that matched this invocation (empty for non-pattern commands).
    pub matched_paths: Vec<String>,
    /// When `true`, runs verbatim without `{scope_target}` or `{test_filter}` expansion.
    pub post_always: bool,
}
