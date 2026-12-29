//! Fail-closed `ResolvedWorkflow` validation, command pattern selection, and guidance budgeting.

mod commands;
mod gates;
mod glob_warnings;
mod options;
mod retry;

pub use super::limits::{check_guidance_budget, resolve_and_budget_guidance};
pub use commands::resolve_command_for_scope;
pub use glob_warnings::collect_workflow_glob_warnings;
pub use options::{ResolvedCommandInvocation, WorkflowValidationOptions};

use super::schema::ResolvedWorkflow;
use commands::validate_commands;
use gates::{collect_all_task_gate_ids, validate_gate_container, GateScopeKind};
use options::{is_subsystem_effectively_enabled, validate_tool_name};

use crate::types::SaveAction;
use acdd_core::config::ensure_not_blank;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::is_valid_scope_glob;
use acdd_core::ports::CompositeDomainProvider;

/// Validate a `ResolvedWorkflow` fail-closed against `DomainProvider` capabilities, `modules:`, and all schema invariants.
pub fn validate_workflow(
    profile: &ResolvedWorkflow,
    opts: &WorkflowValidationOptions<'_>,
) -> Result<(), AcddError> {
    if profile.version != 2 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid profile version {}; expected 2", profile.version),
        ));
    }

    // Prefix the registry's own typed error so FEATURE_NOT_COMPILED survives workflow validation.
    let scoped = |scope: &str, err: AcddError| AcddError {
        message: format!("invalid {scope} modules: {}", err.message),
        ..err
    };
    profile
        .modules
        .validate()
        .map_err(|err| scoped("workflow", err))?;
    if let Some(acdd_mods) = opts.acdd_modules {
        acdd_mods
            .validate()
            .map_err(|err| scoped("workspace", err))?;
    }

    for req in &profile.modules.required {
        if !is_subsystem_effectively_enabled(req, &profile.modules, opts.acdd_modules) {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!(
                    "required subsystem '{req}' is disabled in effective modules configuration"
                ),
            ));
        }
    }

    if profile.save == SaveAction::Snapshot {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "snapshot save is only allowed on leaf task gates",
        ));
    }
    profile.limits.validate()?;
    validate_extensions(profile)?;
    validate_protected_paths(profile)?;
    validate_paths_map(profile)?;
    validate_proof_catalog(profile)?;
    validate_agents(profile)?;
    validate_commands(profile)?;

    let empty_providers = CompositeDomainProvider::default();
    let providers = opts.domain_providers.unwrap_or(&empty_providers);

    for tool in &profile.default_tools {
        validate_tool_name(
            tool,
            &profile.modules,
            opts.acdd_modules,
            providers,
            "default_tools",
        )?;
    }

    let task_gate_ids = collect_all_task_gate_ids(&profile.gates);
    validate_gate_container(
        profile,
        &profile.gates,
        GateScopeKind::Root,
        &task_gate_ids,
        opts,
    )?;
    retry::validate_retry_policies(&profile.gates)?;

    // Terminal root_gate check: last root_gate (and any gate with archive/prune) must not have `pass:`.
    if let Some(last_root_gate) = profile
        .gates
        .iter()
        .rev()
        .find(|g| !g.is_swarm() && g.gates.is_empty())
    {
        if last_root_gate.pass.is_some() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "terminal root_gate '{}' must not declare 'pass:'",
                    last_root_gate.id
                ),
            ));
        }
    }

    Ok(())
}

fn validate_extensions(profile: &ResolvedWorkflow) -> Result<(), AcddError> {
    for ext in profile
        .extensions
        .required
        .iter()
        .chain(&profile.extensions.optional)
    {
        ensure_not_blank(ext, "workflow extensions entry cannot be empty")?;
    }
    Ok(())
}

fn validate_protected_paths(profile: &ResolvedWorkflow) -> Result<(), AcddError> {
    for pat in &profile.protected_paths {
        if !is_valid_scope_glob(pat) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("protected_paths contains invalid or non-normalized scope glob '{pat}'"),
            ));
        }
    }
    Ok(())
}

fn validate_paths_map(profile: &ResolvedWorkflow) -> Result<(), AcddError> {
    for (name, globs) in &profile.paths {
        if name.trim().is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "workflow paths: entry name cannot be empty",
            ));
        }
        for pat in globs {
            if !is_valid_scope_glob(pat) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("paths.{name} contains invalid or non-normalized scope glob '{pat}'"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_proof_catalog(profile: &ResolvedWorkflow) -> Result<(), AcddError> {
    for (name, def) in &profile.proofs {
        if matches!(name.as_str(), "none" | "command" | "call") {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("proof catalog entry '{name}' uses a reserved built-in proof name"),
            ));
        }
        def.schema
            .validate_schema(&format!("proofs.{name}.schema"))?;
        gates::validate_unique_rejection_kinds(&def.rejection_kinds, &format!("proofs.{name}"))?;
    }
    Ok(())
}

fn validate_agents(profile: &ResolvedWorkflow) -> Result<(), AcddError> {
    for (name, agent) in &profile.agents {
        ensure_not_blank(name, "agent name cannot be empty")?;
        if let Some(runner) = &agent.runner {
            ensure_not_blank(
                runner,
                format!("agents.{name}.runner cannot be empty when specified"),
            )?;
        }
    }
    Ok(())
}
