//! Gate graph topology, sibling uniqueness, selector, and transition routing validation.

use super::proofs::collect_effective_rejection_kinds;
use crate::workflow::schema::{FailRouting, GateDef, ResolvedWorkflow};
use acdd_core::contracts::ids::{GateId, GateSelector};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::GateMode;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::workflow::validate) enum GateScopeKind {
    Root,
    RootContainerChild,
    TaskGate,
}

pub(in crate::workflow::validate) fn collect_all_task_gate_ids(
    gates: &[GateDef],
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for g in gates {
        if let Some(sw) = &g.swarm {
            collect_gate_ids_recursive(&sw.gates, &mut out);
        }
    }
    out
}

pub(super) fn collect_gate_ids_recursive(gates: &[GateDef], out: &mut BTreeSet<String>) {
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

pub(super) fn collect_sibling_gate_ids(gates: &[GateDef]) -> Result<BTreeSet<String>, AcddError> {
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

pub(super) fn check_child_container_policy(
    gate: &GateDef,
    scope_kind: GateScopeKind,
) -> Result<GateScopeKind, AcddError> {
    if gate.save.archive() || gate.save.prune() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "container gate '{}': archive and prune are only allowed on leaf root_gate nodes",
                gate.id
            ),
        ));
    }
    Ok(match scope_kind {
        GateScopeKind::Root | GateScopeKind::RootContainerChild => {
            GateScopeKind::RootContainerChild
        }
        GateScopeKind::TaskGate => GateScopeKind::TaskGate,
    })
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

pub(super) fn validate_gate_transitions(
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

pub(super) fn validate_gate_selector(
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
