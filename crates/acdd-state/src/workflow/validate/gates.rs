//! Recursive gate container, swarm, transition, selector, and proof validation.

use super::options::{ensure_domain_enabled, validate_tool_name, WorkflowValidationOptions};
use crate::types::{RejectionKind, SaveAction};
use crate::workflow::schema::{
    CommandDef, ContextEntry, FailRouting, GateDef, GateGuidanceRef, NeedRequirement, ProofDef,
    ProofKind, ResolvedWorkflow, SavePolicy,
};
use crate::workflow::when::WhenExpr;
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{GateId, GateSelector};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::is_valid_scope_glob;
use acdd_core::ports::{CompositeDomainProvider, ContextRef};
use acdd_core::{GateMode, SwarmDef, WithSource};
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GateScopeKind {
    Root,
    RootContainerChild,
    TaskGate,
}

pub(super) fn collect_all_task_gate_ids(gates: &[GateDef]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for g in gates {
        if let Some(sw) = &g.swarm {
            collect_gate_ids_recursive(&sw.gates, &mut out);
        }
    }
    out
}

fn collect_gate_ids_recursive(gates: &[GateDef], out: &mut BTreeSet<String>) {
    for g in gates {
        if !g.id.is_empty() {
            out.insert(g.id.clone());
        }
        collect_gate_ids_recursive(&g.gates, out);
        if let Some(ref sw) = g.swarm {
            collect_gate_ids_recursive(&sw.gates, out);
        }
    }
}

fn validate_swarm_over_expr(
    expr: &str,
    gate_id: &str,
    known_gates: &BTreeSet<String>,
) -> Result<(), AcddError> {
    for (root, _path) in WithSource::parse_coalesce_branches(expr)? {
        match root {
            acdd_core::contracts::swarm::NamespaceRoot::Spec | acdd_core::contracts::swarm::NamespaceRoot::Input => {}
            acdd_core::contracts::swarm::NamespaceRoot::Gate(ref id) if known_gates.contains(id) => {}
            other => return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("gate '{gate_id}': swarm.over references unsupported namespace root '{other:?}'; only spec.*, input.*, and known <gate_id>.* are permitted"),
            )),
        }
    }
    Ok(())
}

fn validate_swarm_container(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    sw: &SwarmDef<GateDef>,
    known_gates: &BTreeSet<String>,
    task_gate_ids: &BTreeSet<String>,
    opts: &WorkflowValidationOptions<'_>,
) -> Result<(), AcddError> {
    let err = |msg: &str| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate '{}': {msg}", gate.id),
        )
    };
    if !gate.gates.is_empty() {
        return Err(err("cannot declare both 'swarm' and 'gates'"));
    }
    if gate.with.is_some() {
        return Err(err("'with:' is forbidden on swarm containers"));
    }
    match &sw.over {
        WithSource::Expr(expr) => validate_swarm_over_expr(expr, &gate.id, known_gates)?,
        WithSource::List(items) if items.is_empty() => {
            return Err(err("swarm.over list cannot be empty"))
        }
        WithSource::List(items) => {
            for expr in items {
                validate_swarm_over_expr(expr, &gate.id, known_gates)?;
            }
        }
        WithSource::Count { .. } | WithSource::Items { .. } => {}
    }
    if sw.max_concurrency == Some(0) {
        return Err(err("swarm.max_concurrency must be >= 1"));
    }
    if let Some(ref sup) = sw.supervisor {
        if !profile.agents.contains_key(&sup.agent) {
            return Err(err(&format!(
                "swarm.supervisor references unknown agent '{}'",
                sup.agent
            )));
        }
        if sup.wake_on.is_empty() {
            return Err(err("swarm.supervisor.wake_on cannot be empty"));
        }
        if let Some(bad) = sup.wake_on.iter().find(|t| {
            !matches!(
                t.as_str(),
                "stuck" | "escalated" | "reject" | "failed" | "stalled"
            )
        }) {
            return Err(err(&format!("swarm.supervisor.wake_on contains unsupported trigger '{bad}'; expected stuck|escalated|reject|failed|stalled")));
        }
        if sup.max_interventions == Some(0) {
            return Err(err("swarm.supervisor.max_interventions must be >= 1"));
        }
    }
    if gate.save.archive() || gate.save.prune() {
        return Err(err(
            "archive/prune are only allowed on leaf root_gate nodes",
        ));
    }
    if sw.gates.is_empty() {
        return Ok(());
    }
    validate_gate_container(
        profile,
        &sw.gates,
        GateScopeKind::TaskGate,
        task_gate_ids,
        opts,
    )
}

fn collect_sibling_gate_ids(gates: &[GateDef]) -> Result<BTreeSet<String>, AcddError> {
    let mut sibling_ids = BTreeSet::new();
    for gate in gates {
        if gate.id.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "gate id cannot be empty",
            ));
        }
        GateId::new(&gate.id)?;
        if !sibling_ids.insert(gate.id.clone()) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("duplicate gate id '{}' in container", gate.id),
            ));
        }
    }
    Ok(sibling_ids)
}

fn validate_child_gate_container(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    scope_kind: GateScopeKind,
    task_gate_ids: &BTreeSet<String>,
    opts: &WorkflowValidationOptions<'_>,
) -> Result<(), AcddError> {
    if gate.save.archive() || gate.save.prune() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "container gate '{}': archive and prune are only allowed on leaf root_gate nodes",
                gate.id
            ),
        ));
    }
    let child_kind = match scope_kind {
        GateScopeKind::Root | GateScopeKind::RootContainerChild => {
            GateScopeKind::RootContainerChild
        }
        GateScopeKind::TaskGate => GateScopeKind::TaskGate,
    };
    validate_gate_container(profile, &gate.gates, child_kind, task_gate_ids, opts)
}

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
    known_gates.extend(profile.proofs.keys().cloned());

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
            validate_swarm_container(profile, gate, sw, &known_gates, task_gate_ids, opts)?;
        }
        if !gate.gates.is_empty() {
            validate_child_gate_container(profile, gate, scope_kind, task_gate_ids, opts)?;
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

pub(super) fn validate_unique_rejection_kinds(
    kinds: &[RejectionKind],
    ctx: &str,
) -> Result<(), AcddError> {
    let mut seen = BTreeSet::new();
    for kind in kinds {
        if !seen.insert(kind.as_str()) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: duplicate rejection_kinds entry '{kind}'"),
            ));
        }
    }
    Ok(())
}

fn collect_effective_rejection_kinds(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    include_children: bool,
    out: &mut BTreeSet<String>,
) {
    out.extend(gate.proof.effective_rejection_kinds(&profile.proofs));
    if include_children {
        for child in &gate.gates {
            collect_effective_rejection_kinds(profile, child, true, out);
        }
        if let Some(ref sw) = gate.swarm {
            for child in &sw.gates {
                collect_effective_rejection_kinds(profile, child, true, out);
            }
        }
    }
}

fn validate_transition_targets(
    gate_id: &str,
    ctx: &str,
    label: &str,
    targets: &[&GateId],
    sibling_ids: &BTreeSet<String>,
) -> Result<(), AcddError> {
    for &target in targets {
        if target.as_str() == gate_id {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: '{label}:' cannot point to itself"),
            ));
        }
        if !sibling_ids.contains(target.as_str()) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: '{label}:' references unknown sibling gate '{target}'"),
            ));
        }
    }
    Ok(())
}

fn validate_gate_transitions(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    ctx: &str,
    sibling_ids: &BTreeSet<String>,
) -> Result<(), AcddError> {
    if let Some(pass_target) = &gate.pass {
        validate_transition_targets(&gate.id, ctx, "pass", &[pass_target], sibling_ids)?;
    }
    if let Some(exhausted_target) = &gate.on_exhausted {
        validate_transition_targets(
            &gate.id,
            ctx,
            "on_exhausted",
            &[exhausted_target],
            sibling_ids,
        )?;
        if gate.pass.as_ref() == Some(exhausted_target) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: 'pass:' and 'on_exhausted:' cannot target the same gate"),
            ));
        }
    }
    let Some(fail_routing) = &gate.fail else {
        return Ok(());
    };
    let targets = fail_routing.target_gates();
    validate_transition_targets(&gate.id, ctx, "fail", &targets, sibling_ids)?;
    if targets.iter().any(|t| gate.pass.as_ref() == Some(*t)) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: 'pass:' and 'fail:' cannot target the same gate"),
        ));
    }
    if let FailRouting::Routes(entries) = fail_routing {
        let mut declared_kinds = BTreeSet::new();
        collect_effective_rejection_kinds(
            profile,
            gate,
            gate.mode == GateMode::Parallel,
            &mut declared_kinds,
        );
        for entry in entries {
            if !declared_kinds.contains(entry.kind.as_str()) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "{ctx}: fail route key '{}' is not declared in proof rejection_kinds (declared: {:?})",
                        entry.kind, declared_kinds
                    ),
                ));
            }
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
    if matches!(gate.save, SavePolicy::Handoff(_)) {
        if scope_kind != GateScopeKind::Root || is_container {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: 'save: handoff' is only permitted on non-container root_gate"),
            ));
        }
        if gate.pass.is_some() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: terminal root_gate with 'save: handoff' must not declare 'pass:'"),
            ));
        }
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
    if let Some(call_ref) = &gate.call {
        acdd_core::contracts::ids::ActionId::new(call_ref)?;
        let domain = call_ref.split('.').next().unwrap_or("");
        ensure_domain_enabled(domain, &profile.modules, opts.acdd_modules, ctx)?;
        let default_params = json!({});
        let params = gate.with.as_ref().unwrap_or(&default_params);
        providers.validate_action_ref(call_ref, params)?;
    }
    for chk in &gate.checks {
        reject_legacy_lens_or_scope(&chk.check, ctx, "checks:")?;
        let domain = chk.check.split('.').next().unwrap_or("");
        ensure_domain_enabled(domain, &profile.modules, opts.acdd_modules, ctx)?;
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

fn validate_gate_selector(
    sel: &GateSelector,
    self_id: &str,
    scope_kind: GateScopeKind,
    sibling_ids: &BTreeSet<String>,
    task_gate_ids: &BTreeSet<String>,
    field: &str,
) -> Result<(), AcddError> {
    match sel {
        GateSelector::Local(parts) => {
            if parts.len() == 1 && parts[0].as_str() == self_id {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("gate '{self_id}': '{field}' cannot reference itself"),
                ));
            }
            let target = parts[0].as_str();
            if !sibling_ids.contains(target) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("gate '{self_id}': '{field}' references unknown gate '{sel}'"),
                ));
            }
        }
        GateSelector::AllTasksGate(parts) => {
            if scope_kind != GateScopeKind::Root {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "gate '{self_id}': '{field}' selector '{sel}' is only valid on root gates"
                    ),
                ));
            }
            let leaf = parts.last().map(|g| g.as_str()).unwrap_or("");
            if !task_gate_ids.contains(leaf) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "gate '{self_id}': '{field}' selector '{sel}' does not match any task gate"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn validate_schema_contour_gate_constraints(
    gate: &GateDef,
    schema: &acdd_core::contracts::schema::SchemaDef,
    ctx: &str,
    proof_label: &str,
) -> Result<(), AcddError> {
    if schema.properties.contains_key("contours") {
        if gate.command.is_some() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: {proof_label} cannot be combined with 'command'"),
            ));
        }
        if gate.agent.is_none() || gate.contours.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: {proof_label} requires 'agent' and non-empty 'contours'"),
            ));
        }
    }
    Ok(())
}

fn validate_gate_proof(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    ctx: &str,
) -> Result<(), AcddError> {
    match &gate.proof {
        ProofDef::Kind(ProofKind::None) => {}
        ProofDef::Kind(ProofKind::Command) => {
            if gate.command.is_none() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: 'proof: command' requires 'command'"),
                ));
            }
        }
        ProofDef::Kind(ProofKind::Call) => {
            if gate.call.is_none() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: 'proof: call' requires 'call'"),
                ));
            }
        }
        ProofDef::Named(name) | ProofDef::ResolvedNamed { name, .. } => {
            let Some(catalog_entry) = profile.proofs.get(name) else {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: unknown proof catalog '{name}'"),
                ));
            };
            catalog_entry
                .schema
                .validate_schema(&format!("{ctx}.proof.{name}"))?;
            validate_schema_contour_gate_constraints(
                gate,
                &catalog_entry.schema,
                ctx,
                &format!("catalog proof '{name}'"),
            )?;
            if gate.call.is_none() && gate.agent.is_none() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: catalog proof '{name}' requires 'call' or 'agent'"),
                ));
            }
        }
        ProofDef::Scheme {
            scheme,
            rejection_kinds,
        } => {
            scheme.validate_schema(&format!("{ctx}.proof.scheme"))?;
            validate_unique_rejection_kinds(rejection_kinds, &format!("{ctx}.proof.scheme"))?;
            validate_schema_contour_gate_constraints(gate, scheme, ctx, "inline scheme proof")?;
            if gate.call.is_none() && gate.agent.is_none() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: inline scheme proof requires 'call' or 'agent'"),
                ));
            }
        }
    }
    Ok(())
}

/// Removed check, lens, and scope names with their migration hint (no aliases are accepted).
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

fn reject_legacy_lens_or_scope(raw: &str, ctx: &str, field: &str) -> Result<(), AcddError> {
    match REMOVED_REFS.iter().find(|(name, _)| *name == raw) {
        Some((_, hint)) => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: legacy '{raw}' in {field} is no longer supported"),
        )
        .with_hint(*hint)),
        None => Ok(()),
    }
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
        reject_legacy_lens_or_scope(pat, ctx, "scope:")?;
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
