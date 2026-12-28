//! Module gating, profile validation, and effective isolation for resolved profiles.

use crate::types::{IsolationMode, WorktreeLifecycle};
use crate::usecases::config::StateEngineConfig;
use crate::workflow::{validate_workflow, ResolvedWorkflow, WorkflowValidationOptions};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::subsystems::{SubsystemId, SubsystemRegistry};

/// Fail closed with `FEATURE_DISABLED` when `modules.state` is disabled.
pub fn ensure_state_enabled(config: &StateEngineConfig) -> Result<(), AcddError> {
    if !config.modules.is_subsystem_enabled(SubsystemId::State) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "state subsystem is disabled in modules:",
        ));
    }
    Ok(())
}

/// Fail closed with `FEATURE_DISABLED` when `modules.blackboard` (or `modules.state`) is disabled.
pub fn ensure_blackboard_enabled(config: &StateEngineConfig) -> Result<(), AcddError> {
    ensure_state_enabled(config)?;
    if !config.modules.is_subsystem_enabled(SubsystemId::Blackboard) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "blackboard subsystem is disabled in modules:",
        ));
    }
    Ok(())
}

/// Compute the effective intersection of workspace `modules:` and profile `modules:`.
pub fn effective_modules_for_profile(
    workspace_modules: &SubsystemRegistry,
    profile_modules: &SubsystemRegistry,
) -> SubsystemRegistry {
    let mut merged = profile_modules.clone();
    for item in &workspace_modules.disabled {
        merged.disabled.insert(item.clone());
    }
    for sub in SubsystemId::ALL {
        if !workspace_modules.is_subsystem_enabled(sub) {
            merged.disabled.insert(sub.as_str().to_owned());
        }
    }
    for (domain, &enabled) in &workspace_modules.domains {
        merged
            .domains
            .entry(domain.clone())
            .and_modify(|cur| *cur = *cur && enabled)
            .or_insert(enabled);
    }
    for req in &workspace_modules.required {
        merged.required.insert(req.clone());
    }
    merged
}

/// Validate a resolved workflow fail-closed against `providers`, `modules:`, and command bindings.
pub fn validate_profile_fail_closed(
    config: &StateEngineConfig,
    workflow: &ResolvedWorkflow,
    providers: &CompositeDomainProvider,
    require_bound_commands: bool,
) -> Result<(), AcddError> {
    let spec_cols = acdd_core::spec::effective_spec_collections(&config.spec_collections);
    let opts = WorkflowValidationOptions {
        domain_providers: Some(providers),
        acdd_modules: Some(&config.modules),
        spec_collections: Some(&spec_cols),
        require_bound_commands,
    };
    validate_workflow(workflow, &opts)
}

/// Canonical helper applying effective `IsolationMode` and `WorktreeLifecycle` to a resolved
/// profile, neutralizing `save: commit` -> `none` whenever `isolation == IsolationMode::InPlace`.
pub(crate) fn apply_effective_isolation(
    profile: &mut ResolvedWorkflow,
    isolation: IsolationMode,
    worktrees: WorktreeLifecycle,
) {
    profile.git.apply_isolation(isolation, worktrees);
    if isolation == IsolationMode::InPlace {
        profile.neutralize_in_place_save();
    }
}
