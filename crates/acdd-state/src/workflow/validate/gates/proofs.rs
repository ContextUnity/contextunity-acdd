//! Gate proof schema, contour, and rejection-kind validation.

use crate::types::RejectionKind;
use crate::workflow::schema::{GateDef, ProofDef, ProofKind, ResolvedWorkflow};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;

pub(in crate::workflow::validate) fn validate_unique_rejection_kinds(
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

pub(super) fn collect_effective_rejection_kinds(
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

pub(super) fn validate_gate_proof(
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
            if gate.call.is_none() && gate.calls.is_empty() {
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
            if gate.call.is_none() && gate.calls.is_empty() && gate.agent.is_none() {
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
            if gate.call.is_none() && gate.calls.is_empty() && gate.agent.is_none() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: inline scheme proof requires 'call' or 'agent'"),
                ));
            }
        }
    }
    Ok(())
}
