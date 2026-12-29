//! Validation options, resolved invocation types, and tool/domain capability checks.

use crate::workflow::schema::TestFilterConfig;
use acdd_core::config::SpecConfig;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::is_builtin_mcp_tool;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::subsystems::{SubsystemId, SubsystemRegistry};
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

/// Legacy 0.5 tool names explicitly rejected during v2 profile validation.
const LEGACY_TOOL_NAMES: &[&str] = &[
    "task_list",
    "task_claim",
    "task_submit",
    "task_manage",
    "task_blackboard",
    "milestone_init",
    "milestone_verify",
    "milestone_handoff",
    "session_checkpoint",
    "forge_guide",
    "check-write",
];

/// Removed check, lens, and scope names with their migration hint (no aliases are accepted).
/// Coordinated retirement alongside `tests/acdd/spec_schemas/paths.rs` is tracked in `STATE-003`.
const REMOVED_REFS: &[(&str, &str)] = &[
    (
        "docs.instructions",
        "Replace 'docs.instructions' with 'paths.instructions' and declare 'paths.instructions' (or inherit 'base')",
    ),
    (
        "docs.adrs",
        "Replace 'docs.adrs' with 'paths.adrs' and declare 'paths.adrs' (or inherit 'base')",
    ),
    (
        "code.lint",
        "Replace check 'code.lint' with 'lint.lint' (the lint subsystem owns lint checks)",
    ),
    (
        "code.edit_pulse",
        "Replace lens 'code.edit_pulse' with 'lint.edit_pulse' (the lint subsystem owns the edit-pulse lens)",
    ),
];

pub(super) fn reject_legacy_lens_or_scope(
    raw: &str,
    ctx: &str,
    field: &str,
) -> Result<(), AcddError> {
    match REMOVED_REFS.iter().find(|(name, _)| *name == raw) {
        Some((_, hint)) => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: legacy '{raw}' in {field} is no longer supported"),
        )
        .with_hint(*hint)),
        None => Ok(()),
    }
}

pub(super) fn validate_tool_name(
    tool: &str,
    profile_modules: &SubsystemRegistry,
    acdd_modules: Option<&SubsystemRegistry>,
    providers: &CompositeDomainProvider,
    ctx: &str,
) -> Result<(), AcddError> {
    if LEGACY_TOOL_NAMES.contains(&tool)
        || tool.starts_with("task_")
        || tool.starts_with("milestone_")
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: legacy 0.5 tool '{tool}' is not permitted in v2 profiles"),
        ));
    }
    if is_builtin_mcp_tool(tool) {
        if let Some(subsystem) = SubsystemRegistry::subsystem_for_tool(tool) {
            ensure_compiled(subsystem, ctx)?;
            if !is_subsystem_effectively_enabled(subsystem, profile_modules, acdd_modules) {
                return Err(AcddError::new(
                    ErrorCode::DomainCapabilityUnavailable,
                    format!(
                        "{ctx}: built-in tool '{tool}' is unavailable because subsystem '{subsystem}' is disabled"
                    ),
                ));
            }
        }
        return Ok(());
    }
    if !tool.contains('_') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown tool '{tool}'"),
        ));
    }
    let domain = tool.split('_').next().unwrap_or("");
    ensure_domain_enabled(domain, profile_modules, acdd_modules, ctx)?;
    providers.validate_plugin_tool_name(tool)
}

pub(super) fn is_subsystem_effectively_enabled(
    subsystem: &str,
    profile_modules: &SubsystemRegistry,
    acdd_modules: Option<&SubsystemRegistry>,
) -> bool {
    let profile_ok = profile_modules.is_enabled(subsystem);
    let acdd_ok = acdd_modules.is_none_or(|m| m.is_enabled(subsystem));
    profile_ok && acdd_ok
}

pub(super) fn ensure_domain_enabled(
    domain: &str,
    profile_modules: &SubsystemRegistry,
    acdd_modules: Option<&SubsystemRegistry>,
    ctx: &str,
) -> Result<(), AcddError> {
    if SubsystemId::for_provider_domain(domain).is_some() {
        ensure_compiled(domain, ctx)?;
        if !is_subsystem_effectively_enabled(domain, profile_modules, acdd_modules) {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("{ctx}: domain '{domain}' is disabled in modules configuration"),
            ));
        }
        return Ok(());
    }
    if profile_modules.domains.get(domain) == Some(&false)
        || acdd_modules.is_some_and(|m| m.domains.get(domain) == Some(&false))
    {
        return Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!("{ctx}: external domain '{domain}' is disabled in modules configuration"),
        ));
    }
    Ok(())
}

/// Fails `FEATURE_NOT_COMPILED` when `subsystem` is not compiled into the running binary.
fn ensure_compiled(subsystem: &str, ctx: &str) -> Result<(), AcddError> {
    acdd_core::subsystems::not_compiled_error(subsystem).map_or(Ok(()), |msg| {
        Err(AcddError::new(
            ErrorCode::FeatureNotCompiled,
            format!("{ctx}: {msg}"),
        ))
    })
}
