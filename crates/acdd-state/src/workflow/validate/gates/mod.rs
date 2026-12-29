//! Recursive gate container, scope, context, guidance, and report validation.

mod parallel;
mod proofs;
mod topology;

use super::options::{
    ensure_domain_enabled, reject_legacy_lens_or_scope, validate_tool_name,
    WorkflowValidationOptions,
};
use crate::types::SaveAction;
use crate::workflow::schema::{
    CommandDef, ContextEntry, GateDef, GateGuidanceRef, NeedRequirement, ResolvedWorkflow,
    SavePolicy,
};
use crate::workflow::when::WhenExpr;
use acdd_core::config::{ensure_not_blank, SpecConfig};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::is_valid_scope_glob;
use acdd_core::ports::{CompositeDomainProvider, ContextRef};
use acdd_core::GateMode;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

use parallel::validate_swarm_container;
use proofs::validate_gate_proof;
pub(super) use proofs::validate_unique_rejection_kinds;
pub(super) use topology::collect_all_task_gate_ids;
pub(super) use topology::GateScopeKind;
use topology::{
    check_child_container_policy, collect_gate_ids_recursive, collect_sibling_gate_ids,
    validate_gate_selector, validate_gate_transitions,
};

pub(super) fn validate_gate_container(
    profile: &ResolvedWorkflow,
    gates: &[GateDef],
    scope_kind: GateScopeKind,
    task_gate_ids: &BTreeSet<String>,
    opts: &WorkflowValidationOptions<'_>,
) -> Result<(), AcddError> {
    let sibling_ids = collect_sibling_gate_ids(gates)?;
    let mut known_gates = BTreeSet::new();
    collect_gate_ids_recursive(&profile.gates, &mut known_gates);

    for gate in gates {
        if gate.save.post_action() == SaveAction::Snapshot
            && (scope_kind != GateScopeKind::TaskGate || gate.is_swarm() || !gate.gates.is_empty())
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "gate '{}': snapshot save is only allowed on leaf task gates",
                    gate.id
                ),
            ));
        }
        if let Some(when_str) = &gate.when {
            WhenExpr::parse(when_str)?.validate_with_gates(
                &profile.tags,
                &known_gates,
                &format!("gates.{}", gate.id),
            )?;
        }
        if let Some(sw) = &gate.swarm {
            let mut over_roots = known_gates.clone();
            over_roots.extend(profile.proofs.keys().cloned());
            validate_swarm_container(profile, gate, sw, &over_roots)?;
            if !sw.gates.is_empty() {
                validate_gate_container(
                    profile,
                    &sw.gates,
                    GateScopeKind::TaskGate,
                    task_gate_ids,
                    opts,
                )?;
            }
        }
        if !gate.gates.is_empty() {
            let child_kind = check_child_container_policy(gate, scope_kind)?;
            validate_gate_container(profile, &gate.gates, child_kind, task_gate_ids, opts)?;
        }
        let is_container =
            !gate.gates.is_empty() || gate.swarm.as_ref().is_some_and(|s| !s.gates.is_empty());
        validate_single_gate(
            profile,
            gate,
            scope_kind,
            is_container,
            &sibling_ids,
            task_gate_ids,
            opts,
        )?;
    }

    Ok(())
}

fn validate_handoff_save_policy(
    ctx: &str,
    scope_kind: GateScopeKind,
    is_container: bool,
    has_pass_target: bool,
    handoff: &crate::workflow::schema::HandoffSaveConfig,
) -> Result<(), AcddError> {
    if scope_kind != GateScopeKind::Root || is_container {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: 'save: handoff' is only permitted on non-container root_gate"),
        ));
    }
    if handoff.prune && has_pass_target {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: non-terminal 'save: handoff' with 'pass:' must not set 'prune: true'"),
        ));
    }
    for glob in &handoff.allowed_scope {
        if !acdd_core::path_policy::is_valid_scope_glob(glob) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: invalid save.allowed_scope glob '{glob}'"),
            ));
        }
    }
    Ok(())
}

fn validate_single_gate(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    scope_kind: GateScopeKind,
    is_container: bool,
    sibling_ids: &BTreeSet<String>,
    task_gate_ids: &BTreeSet<String>,
    opts: &WorkflowValidationOptions<'_>,
) -> Result<(), AcddError> {
    let empty_providers = CompositeDomainProvider::default();
    let providers = opts.domain_providers.unwrap_or(&empty_providers);
    let ctx = format!("gate '{}'", gate.id);

    if gate.max_attempts < 1 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: max_attempts must be >= 1"),
        ));
    }
    if let SavePolicy::Handoff(handoff) = &gate.save {
        validate_handoff_save_policy(&ctx, scope_kind, is_container, gate.pass.is_some(), handoff)?;
    }
    if let Some(tpl) = gate.save.report() {
        validate_report_path_template(&ctx, tpl, &profile.protected_paths)?;
    }

    validate_gate_proof(profile, gate, &ctx)?;
    validate_gate_transitions(profile, gate, &ctx, sibling_ids)?;

    if gate.mode == GateMode::Parallel && !is_container {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: 'mode: parallel' requires child gates or swarm"),
        ));
    }
    if gate.max_concurrency == Some(0) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: max_concurrency must be >= 1"),
        ));
    }

    for req in &gate.need {
        if matches!(req, NeedRequirement::AnyOf { any_of } if any_of.is_empty()) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: 'need' any_of group cannot be empty"),
            ));
        }
        for sel in req.selectors() {
            validate_gate_selector(
                sel,
                &gate.id,
                scope_kind,
                sibling_ids,
                task_gate_ids,
                "need",
            )?;
        }
    }
    for sel in &gate.independent_from {
        validate_gate_selector(
            sel,
            &gate.id,
            scope_kind,
            sibling_ids,
            task_gate_ids,
            "independent_from",
        )?;
    }

    validate_gate_execution_refs(profile, gate, opts, providers, &ctx)?;
    validate_gate_guidance_and_tools(profile, gate, opts, providers, &ctx)
}

fn validate_gate_execution_refs(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    opts: &WorkflowValidationOptions<'_>,
    providers: &CompositeDomainProvider,
    ctx: &str,
) -> Result<(), AcddError> {
    if let Some(agent_name) = gate
        .agent
        .as_deref()
        .filter(|name| !profile.agents.contains_key(*name))
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown agent '{agent_name}'"),
        ));
    }
    if let Some(coord_name) = gate
        .coordinator
        .as_deref()
        .filter(|name| !profile.agents.contains_key(*name))
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown coordinator '{coord_name}'"),
        ));
    }
    if let Some(exec) = &gate.executor {
        ensure_not_blank(exec.as_str(), format!("{ctx}: executor cannot be empty"))?;
    }
    if let Some(cmd_name) = &gate.command {
        acdd_core::contracts::ids::CommandId::new(cmd_name)?;
        let cmd = profile.commands.get(cmd_name).ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: unknown command '{cmd_name}'"),
            )
        })?;
        if opts.require_bound_commands && matches!(cmd, CommandDef::Unbound { .. }) {
            return Err(AcddError::new(
                ErrorCode::CommandUnbound,
                format!("{ctx}: command slot '{cmd_name}' is unbound"),
            )
            .with_hint(format!(
                "Override commands.{cmd_name} in the active workflow (.acdd/workflows/<workflow>.yaml, e.g. default.yaml) before starting or running it"
            )));
        }
    }
    let default_params = json!({});
    if !gate.calls.is_empty() {
        for call in &gate.calls {
            acdd_core::contracts::ids::ActionId::new(&call.call)?;
            let domain = call.call.split('.').next().unwrap_or("");
            ensure_domain_enabled(domain, &profile.modules, opts.acdd_modules, ctx)?;
            let params = call.with.as_ref().unwrap_or(&default_params);
            providers.validate_action_ref(&call.call, params)?;
        }
    } else if let Some(call_ref) = &gate.call {
        acdd_core::contracts::ids::ActionId::new(call_ref)?;
        let domain = call_ref.split('.').next().unwrap_or("");
        ensure_domain_enabled(domain, &profile.modules, opts.acdd_modules, ctx)?;
        let params = gate.with.as_ref().unwrap_or(&default_params);
        providers.validate_action_ref(call_ref, params)?;
    }
    for chk in &gate.checks {
        reject_legacy_lens_or_scope(chk.check.as_str(), ctx, "checks:")?;
        ensure_domain_enabled(chk.check.domain(), &profile.modules, opts.acdd_modules, ctx)?;
        providers.validate_check_ref(&chk.check, &chk.with)?;
    }
    for entry in &gate.context {
        validate_gate_context_entry(entry, profile, opts, ctx)?;
    }
    validate_gate_scope(gate, profile, opts, ctx)
}

fn validate_gate_guidance_and_tools(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    opts: &WorkflowValidationOptions<'_>,
    providers: &CompositeDomainProvider,
    ctx: &str,
) -> Result<(), AcddError> {
    for g_ref in &gate.guidance {
        match g_ref {
            GateGuidanceRef::Slot(slot) if !profile.guidance.contains_key(slot) => {
                return Err(AcddError::new(
                    ErrorCode::UnknownGuidanceSlot,
                    format!("{ctx}: unknown guidance slot '{slot}'"),
                ));
            }
            GateGuidanceRef::Inline(inline) if inline.inline.trim().is_empty() => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: inline guidance cannot be empty"),
                ));
            }
            GateGuidanceRef::Slot(_) | GateGuidanceRef::Inline(_) => {}
        }
    }
    for contour in &gate.contours {
        if !profile.contours.contains_key(contour) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: unknown contour '{contour}'"),
            ));
        }
    }
    for tool in profile
        .effective_tools(gate)
        .iter()
        .chain(gate.tools_removed_for_validation.iter())
    {
        validate_tool_name(tool, &profile.modules, opts.acdd_modules, providers, ctx)?;
    }
    Ok(())
}

fn validate_named_spec_ref<'a>(
    raw: &str,
    effective_specs: &'a BTreeMap<String, SpecConfig>,
    ctx: &str,
    field: &str,
) -> Result<Vec<(&'a String, &'a SpecConfig)>, AcddError> {
    let name = raw.strip_prefix("specs.").unwrap_or("");
    if name.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: {field} entry '{raw}' must name a registered spec (e.g. 'specs.memories')"
            ),
        ));
    }
    let matched = acdd_core::spec::matching_spec_collections(effective_specs, name);
    if matched.is_empty() {
        let available: Vec<&str> = effective_specs.keys().map(String::as_str).collect();
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown spec reference '{raw}' in {field}"),
        )
        .with_hint(format!(
            "Register 'specs.{name}' in acdd.yaml (registered specs: {available:?})"
        )));
    }
    Ok(matched)
}

fn validate_named_path_ref<'a>(
    raw: &str,
    profile: &'a ResolvedWorkflow,
    ctx: &str,
    field: &str,
) -> Result<&'a [String], AcddError> {
    let name = raw.strip_prefix("paths.").unwrap_or("");
    if name.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: {field} entry '{raw}' must name a declared path group (e.g. 'paths.docs')"
            ),
        ));
    }
    profile.paths.get(name).map(Vec::as_slice).ok_or_else(|| {
        let available: Vec<&str> = profile.paths.keys().map(String::as_str).collect();
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown path reference '{raw}' in {field}"),
        )
        .with_hint(format!(
            "Declare 'paths.{name}: [...]' in the workflow (declared paths: {available:?})"
        ))
    })
}

fn validate_gate_context_entry(
    entry: &ContextEntry,
    profile: &ResolvedWorkflow,
    opts: &WorkflowValidationOptions<'_>,
    ctx: &str,
) -> Result<(), AcddError> {
    let lens = entry.as_str();
    reject_legacy_lens_or_scope(lens, ctx, "context:")?;
    let empty_providers = CompositeDomainProvider::default();
    let providers = opts.domain_providers.unwrap_or(&empty_providers);
    let empty_specs = BTreeMap::new();
    let effective_specs =
        acdd_core::spec::effective_spec_collections(opts.spec_collections.unwrap_or(&empty_specs));

    let ctx_ref = ContextRef::parse(lens)?;
    match &ctx_ref {
        ContextRef::Paths(_) => {
            validate_named_path_ref(lens, profile, ctx, "context:")?;
            if let Some(col_domain) = providers.collection_context_domain() {
                ensure_domain_enabled(col_domain, &profile.modules, opts.acdd_modules, ctx)?;
            }
            providers.validate_context_ref(&ctx_ref, &entry.with)
        }
        ContextRef::Specs(_) => {
            validate_named_spec_ref(lens, &effective_specs, ctx, "context:")?;
            if let Some(col_domain) = providers.collection_context_domain() {
                ensure_domain_enabled(col_domain, &profile.modules, opts.acdd_modules, ctx)?;
            }
            providers.validate_context_ref(&ctx_ref, &entry.with)
        }
        ContextRef::Domain { domain, .. } => {
            ensure_domain_enabled(domain, &profile.modules, opts.acdd_modules, ctx)?;
            providers.validate_context_ref(&ctx_ref, &entry.with)
        }
    }
}

fn validate_allow_protected_paths(
    allow_protected_paths: &[String],
    expanded_scope: &[String],
    ctx: &str,
) -> Result<(), AcddError> {
    if allow_protected_paths.is_empty() {
        return Ok(());
    }
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    for pat in allow_protected_paths {
        if !is_valid_scope_glob(pat) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "{ctx}: allow_protected_paths contains invalid or non-normalized glob '{pat}'"
                ),
            ));
        }
        if !crate::machine::gate::membrane::within_owners(&policy, pat, expanded_scope) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "{ctx}: allow_protected_paths entry '{pat}' is not covered by gate scope {expanded_scope:?}"
                ),
            ));
        }
    }
    Ok(())
}

fn validate_gate_scope(
    gate: &GateDef,
    profile: &ResolvedWorkflow,
    opts: &WorkflowValidationOptions<'_>,
    ctx: &str,
) -> Result<(), AcddError> {
    if gate.scope.is_empty() {
        if !gate.allow_protected_paths.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: 'allow_protected_paths' requires non-empty 'scope:'"),
            ));
        }
        return Ok(());
    }
    let empty_specs = BTreeMap::new();
    let effective_specs =
        acdd_core::spec::effective_spec_collections(opts.spec_collections.unwrap_or(&empty_specs));
    let mut expanded_scope = Vec::new();
    for pat in &gate.scope {
        if pat.starts_with("specs.") {
            let cols = validate_named_spec_ref(pat, &effective_specs, ctx, "scope:")?;
            let patterns: Vec<&str> = cols
                .into_iter()
                .flat_map(|(_, col)| col.patterns())
                .collect();
            if patterns.is_empty() || patterns.iter().any(|p| !is_valid_scope_glob(p)) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: spec reference '{pat}' in scope: resolves to empty or invalid globs {patterns:?}"),
                ));
            }
            expanded_scope.extend(patterns.into_iter().map(str::to_owned));
        } else if pat.starts_with("paths.") {
            let globs = validate_named_path_ref(pat, profile, ctx, "scope:")?;
            if globs.is_empty() || globs.iter().any(|g| !is_valid_scope_glob(g)) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: path reference '{pat}' in scope: resolves to empty or invalid globs {globs:?}"),
                ));
            }
            expanded_scope.extend(globs.iter().cloned());
        } else if !is_valid_scope_glob(pat) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: scope contains invalid or non-normalized scope glob '{pat}'"),
            ));
        } else {
            expanded_scope.push(pat.clone());
        }
    }
    validate_allow_protected_paths(&gate.allow_protected_paths, &expanded_scope, ctx)
}

fn consume_report_placeholder(
    chars: &mut std::str::Chars<'_>,
    ctx: &str,
    raw: &str,
) -> Result<(), AcddError> {
    let mut token = String::new();
    let mut closed = false;
    for next in chars.by_ref() {
        if next == '}' {
            closed = true;
            break;
        }
        if next == '{' {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: malformed placeholder in 'save.report' ('{raw}')"),
            ));
        }
        token.push(next);
    }
    if !closed
        || !matches!(
            token.as_str(),
            "run_id" | "run_name" | "gate_id" | "spec_id"
        )
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: unsupported placeholder '{{{token}}}' in 'save.report'; expected {{run_id}}, {{run_name}}, {{gate_id}}, or {{spec_id}}"
            ),
        ));
    }
    Ok(())
}

fn validate_report_path_template(
    ctx: &str,
    raw: &str,
    protected_paths: &[String],
) -> Result<(), AcddError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed != raw {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: 'save.report' must be a non-empty normalized workspace-relative path"),
        ));
    }
    let mut substituted = String::with_capacity(trimmed.len());
    let mut chars = trimmed.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                consume_report_placeholder(&mut chars, ctx, raw)?;
                substituted.push('x');
            }
            '}' => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: unmatched '}}' in 'save.report' ('{raw}')"),
                ));
            }
            _ => substituted.push(ch),
        }
    }
    if substituted.contains('\\')
        || !acdd_core::fs::workspace_paths::is_normalized_relative(std::path::Path::new(
            &substituted,
        ))
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: 'save.report' must be a normalized workspace-relative path, got '{raw}'"
            ),
        ));
    }
    let default_policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    if !default_policy.is_valid_report_path(&substituted, protected_paths) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: 'save.report' path '{raw}' must resolve under .acdd/reports/*.{{md,json}} without violating protected_paths"
            ),
        ));
    }
    Ok(())
}
