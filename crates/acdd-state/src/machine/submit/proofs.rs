//! Pass-time trace freshness and custom proof schema validation (`contours`, `tasks`, `accepted_snapshot`).

use super::parallel::make_gate_artifact;
use crate::machine::inputs::{MachineGateDef, MachineProfileInput, MachineProofKind, SubmitInput};
use crate::types::{
    ArtifactKind, GateArtifactRecord, GateNodeRecord, NodeStatus, RunGraphSnapshot, TraceStatus,
    ValidatedObservations,
};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub(super) fn verify_pass_trace(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    claim_revision: u32,
    current_tree: &TreeOid,
    expected_execution_digest: Option<&String>,
) -> Result<(), AcddError> {
    let needs_trace = matches!(
        gate.proof,
        MachineProofKind::Command | MachineProofKind::Call
    ) || !gate.checks.is_empty()
        || gate.command.is_some()
        || gate.call.is_some();
    if !needs_trace {
        return Ok(());
    }

    let trace = snapshot
        .traces
        .iter()
        .filter(|t| {
            t.node_id == node.node_id
                && t.claim_revision == claim_revision
                && t.status == TraceStatus::Passed
        })
        .max_by_key(|t| t.trace_row_id.unwrap_or(0))
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::TaskProofUnobserved,
                format!(
                    "missing fresh '{}' verification trace for '{}' at claim_revision {}",
                    TraceStatus::Passed,
                    node.node_id,
                    claim_revision
                ),
            )
        })?;

    if trace.contract_revision != node.contract_revision {
        return Err(AcddError::new(
            ErrorCode::TaskProofUnobserved,
            format!(
                "trace contract_revision {} is stale (current contract_revision: {})",
                trace.contract_revision, node.contract_revision
            ),
        ));
    }

    if let Some(expected_digest) = expected_execution_digest {
        if &trace.execution_digest != expected_digest {
            return Err(AcddError::new(
                ErrorCode::TaskProofUnobserved,
                format!(
                    "trace execution_digest '{}' does not match current '{}'",
                    trace.execution_digest, expected_digest
                ),
            ));
        }
    }

    if gate.save != crate::workflow::SavePolicy::None {
        let tree_after_ok = trace.candidate_tree_after.as_ref() == Some(current_tree);
        if &trace.candidate_tree_before != current_tree || !tree_after_ok {
            return Err(AcddError::new(
                ErrorCode::TaskProofUnobserved,
                format!(
                    "trace candidate trees ({} -> {:?}) do not match current_tree '{}'",
                    trace.candidate_tree_before, trace.candidate_tree_after, current_tree
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn collect_pass_proof_artifacts(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    current_tree: &TreeOid,
    input: &SubmitInput,
    obs: &ValidatedObservations,
) -> Result<Vec<GateArtifactRecord>, AcddError> {
    let mut new_artifacts = Vec::new();
    match &gate.proof {
        MachineProofKind::CustomSchema(schema_name) => {
            let schema = profile.proof_schemas.get(schema_name).ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("proof schema '{schema_name}' is not declared in profile.proofs"),
                )
            })?;
            let val = input.custom_evidence.as_ref().ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "proof schema '{schema_name}' on '{}' requires --evidence JSON",
                        node.node_id
                    ),
                )
            })?;
            schema.validate_value(val, &format!("proof.{schema_name}"))?;
            validate_pre_task_tasks_proof(snapshot, node, schema, schema_name, val)?;
            validate_contours_proof(gate, schema, schema_name, val)?;
            new_artifacts.push(make_gate_artifact(
                snapshot,
                node,
                ArtifactKind::Proof,
                val,
                input,
                obs,
                "custom proof evidence",
            )?);
        }
        _ => {
            if input.custom_evidence.is_some() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "gate '{}' (proof {:?}) does not accept proof --evidence JSON",
                        node.node_id, gate.proof
                    ),
                ));
            }
        }
    }

    let snapshot_payload = json!({
        "gate_id": gate.id.as_str(),
        "definition_digest": gate.definition_digest,
        "accepted_tree": current_tree.as_str(),
        "contract_revision": node.contract_revision,
    });
    new_artifacts.push(make_gate_artifact(
        snapshot,
        node,
        ArtifactKind::AcceptedSnapshot,
        &snapshot_payload,
        input,
        obs,
        "accepted_snapshot",
    )?);
    Ok(new_artifacts)
}

fn validate_task_proof_slice(
    schema_name: &str,
    tref: &str,
    slice_val: &Value,
    expected_refs: &BTreeSet<&str>,
) -> Result<(), AcddError> {
    if let Some(loc_val) = slice_val.get("max_net_loc") {
        if !loc_val.as_i64().is_some_and(|n| n >= 1) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("proof.{schema_name}.tasks.{tref}.max_net_loc must be >= 1"),
            ));
        }
    }
    for (arr_key, peer_key) in [
        ("incoming_seams", "source_task"),
        ("outgoing_seams", "target_task"),
    ] {
        let Some(seams) = slice_val.get(arr_key).and_then(Value::as_array) else {
            continue;
        };
        for (idx, seam) in seams.iter().enumerate() {
            let Some(peer) = seam.get(peer_key).and_then(Value::as_str) else {
                continue;
            };
            if !expected_refs.contains(peer) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "proof.{schema_name}.tasks.{tref}.{arr_key}[{idx}].{peer_key} '{peer}' does not match any non-cancelled task_ref in {expected_refs:?}"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn validate_pre_task_tasks_proof(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    schema: &SchemaDef,
    schema_name: &str,
    val: &Value,
) -> Result<(), AcddError> {
    if !crate::machine::graph::is_pre_task_root_node(snapshot, node)
        || !schema.properties.contains_key("tasks")
    {
        return Ok(());
    }
    let expected_refs: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root() && n.status != NodeStatus::Cancelled)
        .filter_map(|n| n.task_ref.as_ref().map(|t| t.as_str()))
        .collect();
    if expected_refs.is_empty() {
        return Ok(());
    }
    let tasks_obj = val.get("tasks").and_then(Value::as_object).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("proof.{schema_name}.tasks must be an object keyed by task_ref"),
        )
    })?;
    let provided_keys: BTreeSet<&str> = tasks_obj.keys().map(String::as_str).collect();
    let missing_tasks: Vec<&str> = expected_refs.difference(&provided_keys).copied().collect();
    let unknown_tasks: Vec<&str> = provided_keys.difference(&expected_refs).copied().collect();
    if !missing_tasks.is_empty() || !unknown_tasks.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "proof.{schema_name}.tasks keys must match non-cancelled task_ref set 1:1 (missing_tasks: {missing_tasks:?}, unknown_tasks: {unknown_tasks:?}; use plain unquoted task_ref keys)"
            ),
        ));
    }
    for (tref, slice_val) in tasks_obj {
        validate_task_proof_slice(schema_name, tref, slice_val, &expected_refs)?;
    }
    Ok(())
}

fn validate_contours_proof(
    gate: &MachineGateDef,
    schema: &SchemaDef,
    schema_name: &str,
    val: &Value,
) -> Result<(), AcddError> {
    if !schema.properties.contains_key("contours") || gate.contours.is_empty() {
        return Ok(());
    }
    if val
        .get("summary")
        .and_then(Value::as_str)
        .is_some_and(|s| s.trim().is_empty())
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("proof.{schema_name}.summary must not be blank"),
        ));
    }
    let contours_obj = val
        .get("contours")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "proof.{schema_name}.contours must be an object keyed by declared contours"
                ),
            )
        })?;
    let declared: BTreeSet<&str> = gate.contours.iter().map(String::as_str).collect();
    let provided: BTreeSet<&str> = contours_obj.keys().map(String::as_str).collect();
    if declared != provided {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "proof.{schema_name} contours {provided:?} must match declared gate contours {declared:?} 1:1"
            ),
        ));
    }
    for (contour, entry) in contours_obj {
        if entry
            .get("evidence")
            .and_then(Value::as_str)
            .is_some_and(|s| s.trim().is_empty())
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "proof.{schema_name}.contours.{contour}.evidence must not be blank on pass"
                ),
            ));
        }
    }
    Ok(())
}
